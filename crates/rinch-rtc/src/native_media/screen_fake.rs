//! A fake screen picker for tests (`testing::fake_screen`): no portal, no
//! real screen. A share it opens paints a synthetic picture on its own
//! thread, at the options' frame rate, and the test can play the person
//! pressing the desktop's "Stop sharing".

use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::screen::{OnEnded, OnFrame, ScreenHost};
use crate::media::{MediaError, ScreenOptions};

/// The picker's answer and the shares it opened. Cheap to clone; every
/// clone is the same fake. Installed by
/// [`testing::fake_screen`](crate::testing::fake_screen) (and by
/// `testing::reset_devices`) until the next one.
#[derive(Clone, Default)]
pub struct FakeScreen {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Inner {
    /// The person dismisses the picker.
    refuse: AtomicBool,
    /// The machine cannot share (as one without libpipewire): every share
    /// is `NotSupported` before a picker opens.
    unavailable: AtomicBool,
    /// The screen's size (default 1280×720).
    size: Mutex<Option<(u32, u32)>>,
    opens: AtomicU32,
    /// The share running now, if any.
    current: Mutex<Option<Arc<Share>>>,
}

/// One running share.
struct Share {
    /// Its handle was dropped (`stop`, the track dropped).
    dropped: AtomicBool,
    /// Ended from the "desktop": the frames stop.
    stopped: AtomicBool,
    on_ended: Mutex<Option<OnEnded>>,
    frames: AtomicU64,
}

/// What `open` returns: dropping it stops the share, as dropping a real
/// capture does, without `on_ended`.
struct Handle(Arc<Share>);

impl Drop for Handle {
    fn drop(&mut self) {
        self.0.dropped.store(true, Ordering::Release);
    }
}

impl FakeScreen {
    /// From now on the person dismisses the picker (`PermissionDenied`).
    pub fn refuse(&self, refuse: bool) -> &Self {
        self.inner.refuse.store(refuse, Ordering::Release);
        self
    }

    /// From now on the machine cannot share a screen, as one without
    /// libpipewire: `LocalTrack::can_share_screen` and every share are
    /// `NotSupported`, and no picker opens.
    pub fn set_available(&self, available: bool) -> &Self {
        self.inner.unavailable.store(!available, Ordering::Release);
        self
    }

    /// The size of the screen the next share shows.
    pub fn set_size(&self, width: u32, height: u32) -> &Self {
        if let Ok(mut s) = self.inner.size.lock() {
            *s = Some((width.max(1), height.max(1)));
        }
        self
    }

    /// How many times the picker was opened.
    pub fn opens(&self) -> u32 {
        self.inner.opens.load(Ordering::Acquire)
    }

    /// Whether a share is running: opened, its handle held, not stopped.
    pub fn sharing(&self) -> bool {
        self.current().is_some_and(|s| {
            !s.dropped.load(Ordering::Acquire) && !s.stopped.load(Ordering::Acquire)
        })
    }

    /// Whether the last share's handle was dropped: the track let go of
    /// its capture (its stop, its drop, or a share it no longer wanted).
    pub fn dropped(&self) -> bool {
        self.current()
            .is_some_and(|s| s.dropped.load(Ordering::Acquire))
    }

    /// Frames the running (or last) share has painted.
    pub fn frames(&self) -> u64 {
        self.current()
            .map_or(0, |s| s.frames.load(Ordering::Acquire))
    }

    /// The person presses the desktop's "Stop sharing": the frames stop and
    /// the share ends (its track's `on_ended`). Nothing if no share runs.
    pub fn stop_sharing(&self) {
        let Some(share) = self.current() else { return };
        share.stopped.store(true, Ordering::Release);
        let cb = share.on_ended.lock().ok().and_then(|mut c| c.take());
        if let Some(cb) = cb {
            cb();
        }
    }

    fn current(&self) -> Option<Arc<Share>> {
        self.inner.current.lock().ok().and_then(|c| c.clone())
    }
}

/// The synthetic screen: a dark page with light "text" bars, and a white
/// box whose column moves with the frame count. A bright, sharp edge
/// survives the encoder, so a test can find the box on the far side.
pub(crate) fn paint(w: u32, h: u32, frame: u64, out: &mut Vec<u8>) {
    let (w, h) = (w as usize, h as usize);
    out.clear();
    out.resize(w * h * 4, 0);
    let side = (w.min(h) / 4).max(1);
    let travel = w.saturating_sub(side).max(1);
    let bx = (frame as usize * 4) % travel;
    let by = h / 2 - side / 2;
    for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let in_box = (bx..bx + side).contains(&x) && (by..by + side).contains(&y);
        let text = y % 16 < 2 && x % 64 < 48 && !in_box;
        *px = if in_box {
            [255, 255, 255, 255]
        } else if text {
            [90, 90, 90, 255]
        } else {
            [20, 24, 30, 255]
        };
    }
}

impl ScreenHost for FakeScreen {
    fn availability(&self) -> Result<(), MediaError> {
        if self.inner.unavailable.load(Ordering::Acquire) {
            return Err(MediaError::NotSupported(
                "the fake screen is set unavailable".into(),
            ));
        }
        Ok(())
    }

    fn open(
        &self,
        options: &ScreenOptions,
        mut on_frame: OnFrame,
        on_ended: OnEnded,
    ) -> Result<Box<dyn Any + Send>, MediaError> {
        // As the real host: refused before any picker opens.
        self.availability()?;
        self.inner.opens.fetch_add(1, Ordering::AcqRel);
        if self.inner.refuse.load(Ordering::Acquire) {
            return Err(MediaError::PermissionDenied);
        }
        let (w, h) = self
            .inner
            .size
            .lock()
            .ok()
            .and_then(|s| *s)
            .unwrap_or((1280, 720));
        let share = Arc::new(Share {
            dropped: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            on_ended: Mutex::new(Some(on_ended)),
            frames: AtomicU64::new(0),
        });
        if let Ok(mut c) = self.inner.current.lock() {
            *c = Some(share.clone());
        }
        let period = Duration::from_secs_f64(1.0 / f64::from(options.fps.clamp(1, 60)));
        let s = share.clone();
        std::thread::Builder::new()
            .name("rinch-rtc-fake-screen".into())
            .spawn(move || {
                let mut picture = Vec::new();
                while !s.dropped.load(Ordering::Acquire) && !s.stopped.load(Ordering::Acquire) {
                    let n = s.frames.load(Ordering::Acquire);
                    paint(w, h, n, &mut picture);
                    on_frame(&picture, w, h);
                    s.frames.store(n + 1, Ordering::Release);
                    std::thread::sleep(period);
                }
            })
            .map_err(|e| MediaError::Backend(format!("fake screen thread: {e}")))?;
        Ok(Box::new(Handle(share)))
    }
}
