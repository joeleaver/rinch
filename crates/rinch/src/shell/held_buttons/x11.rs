//! The X11 answer (Linux and the BSDs): the pointer's buttons, asked of the X
//! server over rinch's own connection (issue #381).
//!
//! Every question is a synchronous round trip on the event loop's thread:
//! about 4–5 µs to a local server (`XIQueryPointer` or core `QueryPointer`,
//! measured on Xvfb and Xwayland), one network round trip to a remote one.
//! The caller, `rinch_runtime::release_watch`, asks only while a press holds
//! the pointer, on a turn with a mouse move, and at most once per
//! `ASK_INTERVAL` (#3661); a connection that cannot be opened is tried again
//! only after [`RECONNECT_AFTER`].

use std::cell::RefCell;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{ConnectionExt as _, Device, DeviceType, EventMask, XIEventMask};
use x11rb::protocol::xproto::{ConnectionExt as _, KeyButMask};
use x11rb::rust_connection::RustConnection;

/// How long after a failed connect the next question tries again; until then
/// it answers `None` at once. A failed connect is quick on a local display,
/// but to a remote one it can take a network timeout, and each question would
/// block the event loop for it.
pub(crate) const RECONNECT_AFTER: Duration = Duration::from_secs(1);

/// rinch's own connection: the root window it asks about, and the master
/// pointers' XInput 2 devices where the server has XInput 2 (empty: ask the
/// core pointer instead).
pub(crate) struct Probe<C> {
    pub(crate) conn: C,
    pub(crate) root: u32,
    pub(crate) xi_pointers: Vec<u16>,
}

/// The probe, and when opening one last failed.
pub(crate) struct Link<C> {
    probe: Option<Probe<C>>,
    failed_at: Option<Instant>,
}

impl<C> Default for Link<C> {
    fn default() -> Self {
        Self {
            probe: None,
            failed_at: None,
        }
    }
}

thread_local! {
    /// Kept between questions: opening a connection costs far more than one.
    static LINK: RefCell<Link<RustConnection>> = RefCell::new(Link::default());
}

/// The core pointer's buttons that count as held: 4 and 5 are the wheel,
/// and a wheel "button" is pressed and released in the same instant. The
/// core mask has no bit for buttons 6 and up, which is why XInput 2 is
/// asked first.
pub(crate) fn core_mask() -> u16 {
    u16::from(KeyButMask::BUTTON1 | KeyButMask::BUTTON2 | KeyButMask::BUTTON3)
}

/// Whether an XInput 2 button mask (bit `n` is button `n`) holds a button
/// that counts: 1–3, and 8 and up (back, forward and the rest). 4–7 are
/// the vertical and horizontal wheel.
pub(crate) fn xi_mask_holds(buttons: &[u32]) -> bool {
    const WHEEL_AND_UNUSED: u32 = 0b1111_0001; // bit 0 (no button 0), 4–7
    buttons.iter().enumerate().any(|(i, word)| {
        let counted = if i == 0 { !WHEEL_AND_UNUSED } else { u32::MAX };
        word & counted != 0
    })
}

/// The server's master pointers, by XInput 2 device id.
fn master_pointers<C: Connection>(conn: &C) -> Option<Vec<u16>> {
    let reply = conn
        .xinput_xi_query_device(Device::ALL_MASTER)
        .ok()?
        .reply()
        .ok()?;
    Some(
        reply
            .infos
            .iter()
            .filter(|d| d.type_ == DeviceType::MASTER_POINTER)
            .map(|d| d.deviceid)
            .collect(),
    )
}

impl<C: Connection> Probe<C> {
    /// Opens the probe on `conn`, negotiating XInput 2.0 for the master
    /// pointers' full button masks; without it, the core mask is used.
    /// Every master pointer is asked (there is one unless the user made
    /// more, with `xinput create-master`), since the window's events may
    /// come from any of them. A master made or removed later is seen
    /// through the hierarchy events the probe selects on the root.
    pub(crate) fn new(conn: C, screen: usize) -> Option<Self> {
        let root = conn.setup().roots.get(screen)?.root;
        let xi2 = conn
            .xinput_xi_query_version(2, 0)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|v| v.major_version >= 2);
        let xi_pointers = if xi2 {
            // Selected before the devices are read, so a change between the
            // two is not missed. A failed selection only leaves the list as
            // it is now.
            let _ = conn.xinput_xi_select_events(
                root,
                &[EventMask {
                    deviceid: Device::ALL.into(),
                    mask: vec![XIEventMask::HIERARCHY],
                }],
            );
            // XInput 2 without its device list would fall back to the core
            // mask for the connection's life: fail, and let the link retry.
            master_pointers(&conn)?
        } else {
            Vec::new()
        };
        Some(Self {
            conn,
            root,
            xi_pointers,
        })
    }

    /// Reads the master pointers again if the device hierarchy changed since
    /// the last question. The events are already in the connection's buffer
    /// or socket: reading them is no round trip, and the device query is made
    /// only after a change. `None`: the connection broke.
    fn follow_the_hierarchy(&mut self) -> Option<()> {
        let mut changed = false;
        while let Some(event) = self.conn.poll_for_event().ok()? {
            changed |= matches!(event, Event::XinputHierarchy(_));
        }
        if changed && !self.xi_pointers.is_empty() {
            self.xi_pointers = master_pointers(&self.conn)?;
        }
        Some(())
    }

    /// Whether the server holds a button that counts.
    pub(crate) fn any_button_held(&mut self) -> Option<bool> {
        self.follow_the_hierarchy()?;
        if !self.xi_pointers.is_empty() {
            let mut held = false;
            for &device in &self.xi_pointers {
                let reply = self
                    .conn
                    .xinput_xi_query_pointer(self.root, device)
                    .ok()?
                    .reply()
                    .ok()?;
                held |= xi_mask_holds(&reply.buttons);
            }
            return Some(held);
        }
        let reply = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some(u16::from(reply.mask) & core_mask() != 0)
    }
}

impl<C: Connection> Link<C> {
    /// The answer at `now`, opening the probe with `connect` when there is
    /// none. A connection that fails a question is dropped, and the next
    /// question opens another at once; one that cannot be opened is not
    /// tried again until [`RECONNECT_AFTER`] has passed.
    pub(crate) fn any_button_held(
        &mut self,
        now: Instant,
        connect: impl FnOnce() -> Option<Probe<C>>,
    ) -> Option<bool> {
        if self.probe.is_none() {
            if self.failed_at.is_some_and(|at| now < at + RECONNECT_AFTER) {
                return None;
            }
            let Some(probe) = connect() else {
                self.failed_at = Some(now);
                return None;
            };
            self.failed_at = None;
            self.probe = Some(probe);
        }
        let answer = self.probe.as_mut()?.any_button_held();
        if answer.is_none() {
            self.probe = None;
        }
        answer
    }
}

/// The pointer's buttons, on rinch's own connection to the display `DISPLAY`
/// names (the one winit opened the window on).
pub(super) fn any_button_held() -> Option<bool> {
    LINK.with(|link| {
        link.borrow_mut().any_button_held(Instant::now(), || {
            let (conn, screen) = x11rb::connect(None).ok()?;
            Probe::new(conn, screen)
        })
    })
}
