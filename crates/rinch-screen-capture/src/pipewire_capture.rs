//! Linux screen capture via XDG Desktop Portal + PipeWire.
//!
//! Flow:
//! 1. ashpd opens the ScreenCast portal dialog (user picks a screen/window)
//! 2. Portal returns a PipeWire node ID + file descriptor
//! 3. The capture connects to the node through libpipewire, loaded when
//!    the first share opens (`loader`, #3325), and streams frames
//! 4. Frames are converted to RGBA and pushed to the VideoTrack
//!
//! Nothing links libpipewire and nothing generates bindings for it: the
//! few functions used are declared in `ffi`, and the two SPA pods the
//! stream needs are written and read in `pod`. Without the library a share
//! is refused with `CaptureError::Unavailable` before any picker opens.
//!
//! The share ends by itself when the portal closes the session (the
//! person pressed the desktop's "Stop sharing") or the PipeWire stream
//! leaves the graph (its node removed, or an error). Either quits the
//! loop, and the capture reports [`Ended`].

mod convert;
mod ffi;
mod loader;
mod pod;
mod stream;
mod throttle;

pub(crate) use loader::loader;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rinch_av::camera::VideoFrame;
use tracing::{debug, warn};

use crate::{CaptureConfig, CaptureError, Delivery, Ended};
use convert::convert_to_rgba;
use pod::FormatInfo;

/// Persistent tokio runtime for portal D-Bus calls.
///
/// ashpd caches the zbus D-Bus connection in a process-global `OnceLock`.
/// If we create throwaway runtimes, the connection's async tasks (signal dispatch,
/// keepalive) stop when the runtime drops, and the second portal call hangs because
/// D-Bus response signals are never delivered.
///
/// A multi-threaded runtime keeps the event loop alive between `block_on` calls,
/// so the cached D-Bus connection stays healthy.
fn portal_runtime() -> &'static tokio::runtime::Runtime {
    use std::sync::OnceLock;
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("failed to create portal tokio runtime")
    })
}

/// Handle to a running PipeWire screen capture.
pub(crate) struct PipeWireCapture {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for PipeWireCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

/// Information from the portal dialog.
struct PortalResult {
    pw_fd: std::os::fd::OwnedFd,
    node_id: u32,
    /// Send on this to close the portal session from any thread.
    /// The actual close runs on the portal runtime using ashpd's D-Bus connection.
    session_close: tokio::sync::oneshot::Sender<()>,
}

impl PipeWireCapture {
    pub fn start(
        delivery: Delivery,
        config: &CaptureConfig,
        ended: Ended,
    ) -> Result<Self, CaptureError> {
        // Before the picker: without PipeWire there is nothing to pick for.
        let lib = loader().get()?;
        // Set by the portal's `Closed` signal; the loop's timer quits on it.
        let gone = Arc::new(AtomicBool::new(false));
        // Step 1: Run the portal dialog (needs a tokio runtime for ashpd).
        let portal = run_portal_dialog(config, gone.clone())?;

        debug!("portal: node_id={}, fd={:?}", portal.node_id, portal.pw_fd);

        // Step 2: Spawn a PipeWire capture thread.
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = stop.clone();
        let max_fps = config.max_fps;

        let thread = std::thread::Builder::new()
            .name("rinch-screen-capture".into())
            .spawn(move || {
                if let Err(e) =
                    run_pipewire_capture(lib, portal, delivery, max_fps, &stop_clone, &gone)
                {
                    warn!("PipeWire capture error: {e}");
                }
                // Anything but our own stop ends the share by itself.
                if !stop_clone.load(Ordering::Relaxed) {
                    ended.fire();
                }
                debug!("screen capture thread exiting");
            })
            .map_err(|e| CaptureError::Platform(format!("spawn thread: {e}")))?;

        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

/// Open the XDG ScreenCast portal dialog. Blocks until the user selects a source.
fn run_portal_dialog(
    config: &CaptureConfig,
    gone: Arc<AtomicBool>,
) -> Result<PortalResult, CaptureError> {
    use ashpd::desktop::PersistMode;
    use ashpd::desktop::screencast::{CursorMode, Screencast, SourceType};

    // Use the persistent runtime so zbus reuses its D-Bus connection across calls.
    let rt = portal_runtime();

    rt.block_on(async {
        let proxy = Screencast::new()
            .await
            .map_err(|e| CaptureError::Platform(format!("screencast proxy: {e}")))?;

        let session = proxy
            .create_session()
            .await
            .map_err(|e| CaptureError::Platform(format!("create session: {e}")))?;

        let cursor_mode = if config.show_cursor {
            CursorMode::Embedded
        } else {
            CursorMode::Hidden
        };

        proxy
            .select_sources(
                &session,
                cursor_mode,
                SourceType::Monitor | SourceType::Window,
                false,
                None,
                PersistMode::DoNot,
            )
            .await
            .map_err(|e| CaptureError::Platform(format!("select sources: {e}")))?
            .response()
            .map_err(|e| CaptureError::Platform(format!("select sources response: {e}")))?;

        let response = proxy
            .start(&session, None)
            .await
            .map_err(|e| {
                let msg = e.to_string();
                if msg.contains("cancelled") || msg.contains("Cancelled") {
                    CaptureError::Cancelled
                } else {
                    CaptureError::Platform(format!("start: {e}"))
                }
            })?
            .response()
            .map_err(|e| CaptureError::Platform(format!("response: {e}")))?;

        let streams = response.streams();
        if streams.is_empty() {
            // No streams selected — close session immediately and bail.
            let _ = session.close().await;
            return Err(CaptureError::Cancelled);
        }

        let stream = &streams[0];
        let node_id = stream.pipe_wire_node_id();

        let pw_fd = proxy
            .open_pipe_wire_remote(&session)
            .await
            .map_err(|e| CaptureError::Platform(format!("pipewire fd: {e}")))?;

        // The session must stay alive while PipeWire streams frames.
        // Spawn a task on the portal runtime that holds the Session and waits
        // for our close signal, or for the portal to close it (the person
        // stopped sharing from the desktop's own indicator). The close uses
        // ashpd's cached D-Bus connection (same one that created the
        // session) so the portal accepts it.
        let (close_tx, close_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            use futures_util::StreamExt;
            let closed = session.receive_closed().await;
            let by_portal = async {
                match closed {
                    Ok(mut s) => {
                        s.next().await;
                    }
                    // No signal to wait on: only our own close ends it.
                    Err(_) => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                _ = close_rx => {
                    debug!("closing portal session");
                    let _ = session.close().await;
                }
                () = by_portal => {
                    debug!("the portal closed the session");
                    gone.store(true, Ordering::Release);
                }
            }
        });

        Ok(PortalResult {
            pw_fd,
            node_id,
            session_close: close_tx,
        })
    })
}

/// The capture's side of the stream: the throttle, a held frame, and the
/// flags that end it.
struct Capture<'a> {
    delivery: Delivery,
    throttle: throttle::Throttle,
    held: Option<Held>,
    started: std::time::Instant,
    stop: &'a AtomicBool,
    gone: &'a AtomicBool,
}

impl Capture<'_> {
    fn send(&mut self, rgba: Vec<u8>, info: &FormatInfo, now: std::time::Instant) {
        self.throttle.delivered(now);
        self.delivery.deliver(VideoFrame {
            data: rgba,
            width: info.width,
            height: info.height,
            timestamp_us: self.started.elapsed().as_micros() as u64,
        });
    }
}

impl stream::Handler for Capture<'_> {
    fn frame(&mut self, bytes: &[u8], stride: i32, info: FormatInfo) {
        // At most `max_fps`. A buffer that comes too soon is held, not
        // dropped: it may be the last before the screen goes still
        // (`throttle.rs`). The timer delivers it.
        let now = std::time::Instant::now();
        if !self.throttle.due(now) {
            // The newest wins; its buffer is reused, not reallocated.
            let h = self.held.get_or_insert_with(Held::default);
            h.bytes.clear();
            h.bytes.extend_from_slice(bytes);
            (h.info, h.stride) = (info, stride);
            return;
        }
        self.held = None;
        let rgba = convert_to_rgba(bytes, &info, stride);
        if !rgba.is_empty() {
            self.send(rgba, &info, now);
        }
    }

    fn tick(&mut self) -> bool {
        let now = std::time::Instant::now();
        if self.held.is_some()
            && self.throttle.due(now)
            && let Some(Held {
                bytes,
                info,
                stride,
            }) = self.held.take()
        {
            let rgba = convert_to_rgba(&bytes, &info, stride);
            if !rgba.is_empty() {
                self.send(rgba, &info, now);
            }
        }
        self.stop.load(Ordering::Relaxed) || self.gone.load(Ordering::Acquire)
    }
}

/// Connect to PipeWire and stream frames to the VideoTrack, until stopped,
/// the portal closes the session, or the stream leaves the graph.
fn run_pipewire_capture(
    lib: &'static loader::Libpipewire,
    portal: PortalResult,
    delivery: Delivery,
    max_fps: u32,
    stop: &AtomicBool,
    gone: &AtomicBool,
) -> Result<(), String> {
    let PortalResult {
        pw_fd,
        node_id,
        session_close,
    } = portal;
    let throttle = throttle::Throttle::new(max_fps);
    let tick = throttle.tick();
    let mut capture = Capture {
        delivery,
        throttle,
        held: None,
        started: std::time::Instant::now(),
        stop,
        gone,
    };
    let result = stream::run(lib, pw_fd, node_id, tick, &mut capture);
    debug!("PipeWire main loop exited, signaling session close");
    // Signal the portal runtime to close the session via ashpd's D-Bus connection.
    let _ = session_close.send(());
    result
}

/// A buffer the throttle held back: a copy of its bytes, as they were.
#[derive(Default)]
struct Held {
    bytes: Vec<u8>,
    info: FormatInfo,
    stride: i32,
}

#[cfg(test)]
mod tests {
    /// #3325: nothing links libpipewire, so a program with screen capture
    /// starts without it. This test binary has the whole crate in it; its
    /// dynamic section must name no libpipewire. `readelf` is binutils';
    /// where CI requires libpipewire (`RINCH_REQUIRE_LIBPIPEWIRE`) it must
    /// be there too, so the check cannot skip.
    #[test]
    fn the_binary_does_not_link_libpipewire() {
        let exe = std::env::current_exe().expect("the test binary's path");
        let out = match std::process::Command::new("readelf")
            .arg("-d")
            .arg(&exe)
            .output()
        {
            Ok(out) => out,
            Err(e) => {
                assert!(
                    std::env::var_os("RINCH_REQUIRE_LIBPIPEWIRE").is_none(),
                    "readelf is needed for this check: {e}"
                );
                return;
            }
        };
        assert!(out.status.success(), "readelf -d failed: {out:?}");
        let dynamic = String::from_utf8_lossy(&out.stdout);
        // The control: the section was read, and it names libc.
        assert!(
            dynamic.contains("(NEEDED)") && dynamic.contains("libc.so"),
            "readelf showed no NEEDED libc:\n{dynamic}"
        );
        assert!(
            !dynamic.contains("libpipewire"),
            "the binary links libpipewire:\n{dynamic}"
        );
    }
}
