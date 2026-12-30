//! Screen share on the desktop (#3207): the picker seam (`ScreenHost`), the
//! system backend (the XDG portal through rinch-screen-capture, with the
//! `media-screen` feature on Linux), and the frames' fit to
//! [`ScreenOptions`]' largest picture. The tests' fake portal is in
//! `screen_fake.rs`.
//!
//! `open_screen` runs the picker on its own thread (`rinch-rtc-screen-<key>`:
//! the portal's dialog blocks until the person picks), and the track's
//! future finishes on the thread that asked, where the capture handle is kept
//! with the other devices (`CAPTURES`). A share the person stops from the
//! desktop's own controls ends the track there, as an unplugged microphone
//! does.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rinch_core::worker_loop::Home;

use super::{CAPTURES, Capture, LocalSource, start_local, stop_local};
use crate::media::{self, MediaError, MediaKind, ScreenOptions, VideoSourceWriter};
use crate::native_codec::ContentHint;

/// Hands a captured frame over: RGBA8, rows tightly packed.
pub(crate) type OnFrame = Box<dyn FnMut(&[u8], u32, u32) + Send>;
/// The share ended by itself: the person stopped it, or the stream failed.
/// Not called when the handle is dropped.
pub(crate) type OnEnded = Box<dyn FnOnce() + Send>;

/// What opens a screen share. `open` blocks until the person picks (it
/// runs on the picker thread) and returns the running capture: dropping it
/// stops the capture without calling `on_ended`.
pub(crate) trait ScreenHost: Send + Sync {
    /// Whether `open` can show a picker here, without showing one: the
    /// error `open` would return before it, if any.
    fn availability(&self) -> Result<(), MediaError>;

    fn open(
        &self,
        options: &ScreenOptions,
        on_frame: OnFrame,
        on_ended: OnEnded,
    ) -> Result<Box<dyn Any + Send>, MediaError>;
}

/// The host a test installed (`testing::fake_screen`); the system's
/// otherwise.
static HOST: Mutex<Option<Arc<dyn ScreenHost>>> = Mutex::new(None);

pub(crate) fn set_screen_host(host: Option<Arc<dyn ScreenHost>>) {
    if let Ok(mut h) = HOST.lock() {
        *h = host;
    }
}

fn screen_host() -> Arc<dyn ScreenHost> {
    HOST.lock()
        .ok()
        .and_then(|h| h.clone())
        .unwrap_or_else(|| Arc::new(System))
}

/// The desktop's own picker.
struct System;

/// rinch-screen-capture's refusals as the media errors.
#[cfg(all(feature = "media-screen", target_os = "linux"))]
fn capture_error(e: rinch_screen_capture::CaptureError) -> MediaError {
    use rinch_screen_capture::CaptureError;
    match e {
        CaptureError::Cancelled => MediaError::PermissionDenied,
        // No libpipewire on this machine (#3325): the program runs, and
        // screen share is not offered.
        CaptureError::Unavailable(why) => MediaError::NotSupported(why),
        CaptureError::Unsupported => MediaError::NotSupported(e.to_string()),
        CaptureError::Platform(m) => MediaError::Backend(m),
    }
}

#[cfg(all(feature = "media-screen", target_os = "linux"))]
impl ScreenHost for System {
    fn availability(&self) -> Result<(), MediaError> {
        rinch_screen_capture::availability().map_err(capture_error)
    }

    fn open(
        &self,
        options: &ScreenOptions,
        mut on_frame: OnFrame,
        on_ended: OnEnded,
    ) -> Result<Box<dyn Any + Send>, MediaError> {
        use rinch_screen_capture::{CaptureConfig, ScreenCapture, VideoFrame};
        let config = CaptureConfig {
            max_fps: options.fps,
            show_cursor: options.cursor,
        };
        let capture = ScreenCapture::start_with(
            config,
            Box::new(move |f: &VideoFrame| on_frame(&f.data, f.width, f.height)),
        )
        .map_err(capture_error)?;
        capture.on_ended(on_ended);
        Ok(Box::new(capture))
    }
}

/// Why there is no screen share in this build.
#[cfg(not(all(feature = "media-screen", target_os = "linux")))]
fn no_backend() -> MediaError {
    MediaError::NotSupported(if cfg!(target_os = "linux") {
        "screen share on the desktop needs rinch-rtc's `media-screen` feature".into()
    } else {
        "screen share is not yet supported on this desktop (Linux only)".into()
    })
}

#[cfg(not(all(feature = "media-screen", target_os = "linux")))]
impl ScreenHost for System {
    fn availability(&self) -> Result<(), MediaError> {
        Err(no_backend())
    }

    fn open(
        &self,
        _options: &ScreenOptions,
        _on_frame: OnFrame,
        _on_ended: OnEnded,
    ) -> Result<Box<dyn Any + Send>, MediaError> {
        Err(no_backend())
    }
}

/// [`LocalTrack::can_share_screen`](crate::media::LocalTrack::can_share_screen)
/// on the desktop.
pub(crate) fn screen_availability() -> Result<(), MediaError> {
    screen_host().availability()
}

/// The largest bitrate a screen track's encoder aims for by default, by
/// picture size: more than a camera's, since a sharp screen of text costs
/// more bits than a face, and it runs at a lower frame rate.
pub(crate) fn screen_bitrate(width: u32, height: u32) -> u32 {
    match width * height {
        px if px > 1280 * 720 => 2_500_000,
        px if px > 640 * 480 => 1_500_000,
        _ => 800_000,
    }
}

/// The size a `w`×`h` picture is sent at: scaled down (shape kept) to fit
/// `max_w`×`max_h`, never up. At least 1×1.
pub(crate) fn fit(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let (max_w, max_h) = (max_w.max(1), max_h.max(1));
    if w <= max_w && h <= max_h {
        return (w, h);
    }
    // The tighter of the two ratios, in integers: w/max_w against h/max_h.
    let (dw, dh) = if u64::from(w) * u64::from(max_h) >= u64::from(h) * u64::from(max_w) {
        (
            max_w,
            (u64::from(h) * u64::from(max_w) / u64::from(w)) as u32,
        )
    } else {
        (
            (u64::from(w) * u64::from(max_h) / u64::from(h)) as u32,
            max_h,
        )
    };
    (dw.max(1), dh.max(1))
}

/// Scale RGBA `src` (`sw`×`sh`) down to `dw`×`dh` into `out`, each output
/// pixel the mean of the source pixels in its cell (a box filter: thin text
/// fades rather than vanishing, as nearest-pixel picking would make it).
/// `dw <= sw` and `dh <= sh`. One pass over the source.
pub(crate) fn scale_down(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    out: &mut Vec<u8>,
) {
    debug_assert!(dw <= sw && dh <= sh && dw > 0 && dh > 0);
    out.clear();
    out.resize(dw * dh * 4, 0);
    // Each source column's output column, and how many columns each has.
    let bin: Vec<usize> = (0..sw).map(|x| x * dw / sw).collect();
    let mut cols = vec![0u32; dw];
    for &b in &bin {
        cols[b] += 1;
    }
    let mut acc = vec![0u32; dw * 4];
    let mut y = 0;
    for dy in 0..dh {
        let end = ((dy + 1) * sh / dh).clamp(y + 1, sh);
        acc.fill(0);
        for row in src[y * sw * 4..end * sw * 4].chunks_exact(sw * 4) {
            for (px, &b) in row.as_chunks::<4>().0.iter().zip(&bin) {
                for c in 0..4 {
                    acc[b * 4 + c] += u32::from(px[c]);
                }
            }
        }
        let rows = (end - y) as u32;
        let line = &mut out[dy * dw * 4..(dy + 1) * dw * 4];
        for (dx, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let n = cols[dx] * rows;
            for c in 0..4 {
                px[c] = ((acc[dx * 4 + c] + n / 2) / n) as u8;
            }
        }
        y = end;
    }
}

/// The capture's frame callback: each frame fitted to the options' largest
/// picture, then the track's latest frame.
fn frame_feed(writer: VideoSourceWriter, options: ScreenOptions) -> OnFrame {
    let mut scaled = Vec::new();
    Box::new(move |rgba: &[u8], w: u32, h: u32| {
        // (The track's stop drops the capture, and with it this callback.)
        if rgba.len() != (w as usize) * (h as usize) * 4 {
            return;
        }
        let (dw, dh) = fit(w, h, options.max_width, options.max_height);
        if (dw, dh) == (w, h) {
            writer.push_rgba(rgba, w, h);
        } else {
            scale_down(
                rgba,
                w as usize,
                h as usize,
                dw as usize,
                dh as usize,
                &mut scaled,
            );
            writer.push_rgba(&scaled, dw, dh);
        }
    })
}

/// [`LocalTrack::screen`](crate::media::LocalTrack::screen) on the
/// desktop: the picker on its own thread, then the track's source and
/// pump, on the thread that asked, where the future finishes.
pub(crate) fn open_screen(
    key: u64,
    options: ScreenOptions,
) -> impl std::future::Future<Output = Result<(), MediaError>> + 'static {
    let writer = VideoSourceWriter::new();
    let slot = writer.slot.clone();
    // Set if the share ends before the future finishes on that thread.
    let ended_early = Arc::new(AtomicBool::new(false));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let early = ended_early.clone();
    let home = Home::current();
    let on_ended: OnEnded = Box::new(move || {
        early.store(true, Ordering::Release);
        // As an unplugged microphone: the track ends on its own thread.
        home.run(move || {
            stop_local(key);
            media::local_ended(key);
        });
    });
    let feed = frame_feed(writer, options);
    let picker = std::thread::Builder::new()
        .name(format!("rinch-rtc-screen-{key}"))
        .spawn(move || {
            // A future dropped while the picker was open drops the receiver:
            // the share it returns is dropped here, which stops it.
            let _ = tx.send(screen_host().open(&options, feed, on_ended));
        });
    async move {
        picker.map_err(|e| MediaError::Backend(format!("screen picker thread: {e}")))?;
        let capture = rx
            .await
            .map_err(|_| MediaError::Backend("the screen picker's thread ended".into()))??;
        if ended_early.load(Ordering::Acquire) || !media::local_live(key) {
            // Stopped already (from the desktop, or `stop`): nothing to
            // keep. The track reads ended.
            drop(capture);
            media::local_ended(key);
            return Ok(());
        }
        let source = LocalSource::new(MediaKind::Video, key, Some(slot), options.fps, None);
        source.set_hint(ContentHint::Detail);
        start_local(key, source)?;
        CAPTURES.with(|c| c.borrow_mut().insert(key, Capture::Screen(capture)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The system host's answer, with no fake installed: with
    /// `media-screen` on Linux, whether libpipewire loads (CI installs it
    /// and sets `RINCH_REQUIRE_LIBPIPEWIRE`, so there it must be `Ok`);
    /// without the feature, `NotSupported` naming it.
    #[test]
    fn the_system_host_says_whether_a_share_can_open() {
        let got = System.availability();
        if cfg!(all(feature = "media-screen", target_os = "linux")) {
            if std::env::var_os("RINCH_REQUIRE_LIBPIPEWIRE").is_some() {
                assert!(got.is_ok(), "{got:?}");
            } else {
                assert!(
                    matches!(got, Ok(()) | Err(MediaError::NotSupported(_))),
                    "{got:?}"
                );
            }
        } else {
            assert!(matches!(got, Err(MediaError::NotSupported(_))), "{got:?}");
        }
    }

    #[test]
    fn a_picture_is_fitted_shape_kept_and_never_enlarged() {
        assert_eq!(fit(3840, 2160, 1920, 1080), (1920, 1080));
        assert_eq!(fit(2560, 1600, 1920, 1080), (1728, 1080));
        assert_eq!(fit(3000, 1000, 1920, 1080), (1920, 640));
        assert_eq!(fit(1280, 720, 1920, 1080), (1280, 720));
        // A tall window: the height binds.
        assert_eq!(fit(800, 2000, 1920, 1080), (432, 1080));
        assert_eq!(fit(10_000, 1, 100, 100), (100, 1));
    }

    #[test]
    fn scaling_down_averages_each_cell() {
        // 4×2 → 2×1: each output pixel the mean of a 2×2 block.
        let src: Vec<u8> = [
            [0, 0, 0, 255],
            [100, 0, 0, 255],
            [0, 200, 0, 255],
            [0, 0, 40, 255],
            [100, 0, 0, 255],
            [100, 0, 0, 255],
            [0, 200, 0, 255],
            [0, 0, 40, 255],
        ]
        .concat();
        let mut out = Vec::new();
        scale_down(&src, 4, 2, 2, 1, &mut out);
        assert_eq!(out, [75, 0, 0, 255, 0, 100, 20, 255]);
    }

    #[test]
    fn a_one_pixel_line_survives_a_shrink() {
        // A white column one pixel wide on black, scaled 3:1: it shows as a
        // grey column (a third of white), not lost between samples.
        let (sw, sh) = (30, 6);
        let mut src = vec![0u8; sw * sh * 4];
        for y in 0..sh {
            src[(y * sw + 13) * 4..(y * sw + 14) * 4].copy_from_slice(&[255; 4]);
        }
        let mut out = Vec::new();
        scale_down(&src, sw, sh, 10, 2, &mut out);
        for y in 0..2 {
            assert_eq!(out[(y * 10 + 4) * 4], 85, "row {y}");
            assert_eq!(out[(y * 10 + 3) * 4], 0);
        }
    }

    #[test]
    fn uneven_cells_still_cover_every_source_pixel() {
        // 5×3 → 2×2: the cells are uneven, the mean of a flat picture flat.
        let src = [7u8, 9, 11, 255].repeat(15);
        let mut out = Vec::new();
        scale_down(&src, 5, 3, 2, 2, &mut out);
        assert_eq!(out, [7u8, 9, 11, 255].repeat(4));
    }
}
