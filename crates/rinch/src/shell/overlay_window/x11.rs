//! The X11 half of overlay windows: hints, input shapes and frame geometry over rinch's own x11rb connection.

use std::cell::RefCell;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use x11rb::connection::{Connection, RequestConnection};
use x11rb::properties::WmHints;
use x11rb::protocol::shape::SK;
use x11rb::protocol::xfixes::{ConnectionExt as _, RegionWrapper};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// The X11 window id behind `window`, or `None` for another backend.
fn xid_of(window: &dyn Window) -> Result<Option<u32>, Box<dyn std::error::Error>> {
    Ok(match window.window_handle()?.as_raw() {
        RawWindowHandle::Xlib(h) => Some(h.window as u32),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    })
}

thread_local! {
    /// rinch's own connection for input shapes, XFixes version negotiated.
    /// Kept: a toggle should not open a connection each time.
    static SHAPE_CONN: RefCell<Option<RustConnection>> = const { RefCell::new(None) };
    /// Whether XFixes has been negotiated on [`SHAPE_CONN`]: once per
    /// connection, not once per region (#2741 review).
    static XFIXES_NEGOTIATED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The top-left of `window`'s frame on the root window: the client's own
/// top-left less the left and top `_NET_FRAME_EXTENTS` the window manager
/// published. `Ok(None)` when `window` is not an X11 window or no
/// extents are published.
pub(super) fn frame_origin(
    window: &dyn Window,
) -> Result<Option<(i32, i32)>, Box<dyn std::error::Error>> {
    let Some(xid) = xid_of(window)? else {
        return Ok(None);
    };
    SHAPE_CONN.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            let (conn, _) = x11rb::connect(None)?;
            *slot = Some(conn);
        }
        let conn = slot.as_ref().expect("just connected");
        let result = frame_origin_on(conn, xid);
        if result.is_err() {
            *slot = None;
            FRAME_EXTENTS_ATOM.with(|a| a.set(None));
        }
        result
    })
}

thread_local! {
    /// `_NET_FRAME_EXTENTS` on [`SHAPE_CONN`], interned once.
    static FRAME_EXTENTS_ATOM: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// [`frame_origin`] on a given connection and window id.
pub(crate) fn frame_origin_on<C: Connection>(
    conn: &C,
    xid: u32,
) -> Result<Option<(i32, i32)>, Box<dyn std::error::Error>> {
    let extents = match FRAME_EXTENTS_ATOM.with(std::cell::Cell::get) {
        Some(atom) => atom,
        None => {
            let atom = conn
                .intern_atom(false, b"_NET_FRAME_EXTENTS")?
                .reply()?
                .atom;
            FRAME_EXTENTS_ATOM.with(|a| a.set(Some(atom)));
            atom
        }
    };
    let reply = conn
        .get_property(false, xid, extents, AtomEnum::CARDINAL, 0, 4)?
        .reply()?;
    // left, right, top, bottom.
    let Some((left, top)) = reply
        .value32()
        .map(|v| v.collect::<Vec<u32>>())
        .filter(|v| v.len() == 4)
        .map(|v| (v[0] as i32, v[2] as i32))
    else {
        return Ok(None);
    };
    let root = conn.get_geometry(xid)?.reply()?.root;
    let at = conn.translate_coordinates(xid, root, 0, 0)?.reply()?;
    Ok(Some((at.dst_x as i32 - left, at.dst_y as i32 - top)))
}

/// `(x, y, width, height)` on the desktop.
pub(crate) type CrtcRect = (i32, i32, u32, u32);

/// The rectangle of RandR CRTC `crtc` on the desktop, `(x, y, width,
/// height)`: the monitor's real extent, rotation included (a mode's own
/// size is unrotated). `Ok(None)` for a CRTC that drives nothing.
pub(crate) fn crtc_rect(crtc: u32) -> Result<Option<CrtcRect>, Box<dyn std::error::Error>> {
    use x11rb::protocol::randr::ConnectionExt as _;
    SHAPE_CONN.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            let (conn, _) = x11rb::connect(None)?;
            *slot = Some(conn);
        }
        let conn = slot.as_ref().expect("just connected");
        let result = (|| -> Result<_, Box<dyn std::error::Error>> {
            // RandR 1.2 requests from a client that has not said it knows
            // 1.2 are refused.
            conn.randr_query_version(1, 2)?.reply()?;
            let c = conn
                .randr_get_crtc_info(crtc, x11rb::CURRENT_TIME)?
                .reply()?;
            Ok((c.width > 0 && c.height > 0).then_some((
                c.x as i32,
                c.y as i32,
                c.width as u32,
                c.height as u32,
            )))
        })();
        if result.is_err() {
            *slot = None;
        }
        result
    })
}

/// Give `window` the input shape `rects` (physical px: x, y, width,
/// height; empty passes every pointer event through) or none (`None`, the
/// default: the whole window takes the pointer). `Ok(false)` when
/// `window` is not an X11 window.
pub(super) fn set_input_shape(
    window: &dyn Window,
    rects: Option<&[(i32, i32, i32, i32)]>,
) -> Result<bool, Box<dyn std::error::Error>> {
    let Some(xid) = xid_of(window)? else {
        return Ok(false);
    };
    SHAPE_CONN.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            let (conn, _) = x11rb::connect(None)?;
            *slot = Some(conn);
        }
        let conn = slot.as_ref().expect("just connected");
        let negotiate = !XFIXES_NEGOTIATED.with(|n| n.get());
        let result = set_input_shape_on(conn, xid, rects, negotiate);
        if result.is_err() {
            // A dead connection is not kept for the next toggle.
            *slot = None;
            XFIXES_NEGOTIATED.with(|n| n.set(false));
        } else {
            XFIXES_NEGOTIATED.with(|n| n.set(true));
        }
        result.map(|()| true)
    })
}

/// [`set_input_shape`] on a given connection and window id; `negotiate`
/// asks for the XFixes version first (needed once per connection).
pub(crate) fn set_input_shape_on<C: Connection + RequestConnection>(
    conn: &C,
    xid: u32,
    rects: Option<&[(i32, i32, i32, i32)]>,
    negotiate: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    // The server refuses an XFixes request above the version the client
    // negotiated (none, until this): BadRequest, silently. Once per
    // connection.
    if negotiate {
        conn.xfixes_query_version(5, 0)?.reply()?;
    }
    match rects {
        Some(rects) => {
            let clamp16 = |v: i32| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            let clampu16 = |v: i32| v.clamp(0, u16::MAX as i32) as u16;
            let rects: Vec<x11rb::protocol::xproto::Rectangle> = rects
                .iter()
                .map(|&(x, y, w, h)| x11rb::protocol::xproto::Rectangle {
                    x: clamp16(x),
                    y: clamp16(y),
                    width: clampu16(w),
                    height: clampu16(h),
                })
                .collect();
            let region = RegionWrapper::create_region(conn, &rects)?;
            conn.xfixes_set_window_shape_region(xid, SK::INPUT, 0, 0, region.region())?
                .check()?;
        }
        None => {
            // No input shape: the window's bounding shape, which follows
            // the window as it resizes.
            conn.xfixes_set_window_shape_region(xid, SK::INPUT, 0, 0, x11rb::NONE)?
                .check()?;
        }
    }
    Ok(())
}

/// Set `WM_HINTS.input = False` and the skip-taskbar states on an X11
/// window, before it is mapped. A separate connection: the properties
/// live on the server, and the round trip at the end makes sure the
/// server has them before winit's own connection maps the window.
pub(super) fn set_hints(
    window: &dyn Window,
    no_input: bool,
    skip_taskbar: bool,
    sticky: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(xid) = xid_of(window)? else {
        return Ok(());
    };
    let (conn, _) = x11rb::connect(None)?;
    set_hints_on(&conn, xid, no_input, skip_taskbar, sticky)
}

/// [`set_hints`] on a given connection and window id.
pub(crate) fn set_hints_on<C: Connection + RequestConnection>(
    conn: &C,
    xid: u32,
    no_input: bool,
    skip_taskbar: bool,
    sticky: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if no_input {
        let mut hints = WmHints::get(conn, xid)?.reply()?.unwrap_or_default();
        hints.input = Some(false);
        hints.set(conn, xid)?;
    }
    let mut states = Vec::new();
    if skip_taskbar {
        states.push(b"_NET_WM_STATE_SKIP_TASKBAR".as_slice());
        states.push(b"_NET_WM_STATE_SKIP_PAGER".as_slice());
    }
    if sticky {
        states.push(b"_NET_WM_STATE_STICKY".as_slice());
        // EWMH: 0xFFFFFFFF is "all desktops"; read by the window
        // manager when the window is mapped.
        let desktop = conn.intern_atom(false, b"_NET_WM_DESKTOP")?.reply()?.atom;
        conn.change_property32(
            PropMode::REPLACE,
            xid,
            desktop,
            AtomEnum::CARDINAL,
            &[0xFFFF_FFFF],
        )?;
    }
    if !states.is_empty() {
        let state = conn.intern_atom(false, b"_NET_WM_STATE")?.reply()?.atom;
        let mut atoms = Vec::with_capacity(states.len());
        for name in states {
            atoms.push(conn.intern_atom(false, name)?.reply()?.atom);
        }
        // APPEND, not REPLACE: winit may already have written a state.
        conn.change_property32(PropMode::APPEND, xid, state, AtomEnum::ATOM, &atoms)?;
    }
    // A round trip: the server has processed everything above.
    conn.get_input_focus()?.reply()?;
    Ok(())
}
