//! Linux screen capture via XDG Desktop Portal + PipeWire.
//!
//! Flow:
//! 1. ashpd opens the ScreenCast portal dialog (user picks a screen/window)
//! 2. Portal returns a PipeWire node ID + file descriptor
//! 3. pipewire-rs connects to the node and streams frames
//! 4. Frames are converted to RGBA and pushed to the VideoTrack
//!
//! The share ends by itself when the portal closes the session (the
//! person pressed the desktop's "Stop sharing") or the PipeWire stream
//! leaves the graph (its node removed, or an error). Either quits the
//! loop, and the capture reports [`Ended`](crate::Ended).

mod throttle;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rinch_av::camera::VideoFrame;
use tracing::{debug, warn};

use crate::{CaptureConfig, CaptureError, Delivery, Ended};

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
        // Set by the portal's `Closed` signal or the stream leaving the
        // graph; the loop's timer quits on it.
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
                if let Err(e) = run_pipewire_capture(portal, delivery, max_fps, &stop_clone, gone) {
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

/// Connect to PipeWire and stream frames to the VideoTrack.
fn run_pipewire_capture(
    portal: PortalResult,
    delivery: Delivery,
    max_fps: u32,
    stop: &AtomicBool,
    gone: Arc<AtomicBool>,
) -> Result<(), String> {
    use pipewire as pw;
    use pw::spa::param::format::{FormatProperties, MediaSubtype, MediaType};
    use pw::spa::param::video::VideoFormat;
    use pw::spa::pod::serialize::PodSerializer;
    use pw::spa::pod::{ChoiceValue, Object, Property, PropertyFlags, Value};
    use pw::spa::utils::{Choice, ChoiceEnum, ChoiceFlags, Id, SpaTypes};

    let PortalResult {
        pw_fd,
        node_id,
        session_close,
    } = portal;

    pw::init();

    let mainloop = pw::main_loop::MainLoop::new(None).map_err(|e| format!("MainLoop::new: {e}"))?;

    let context = pw::context::Context::new(&mainloop).map_err(|e| format!("Context::new: {e}"))?;

    let core = context
        .connect_fd(pw_fd, None)
        .map_err(|e| format!("connect_fd: {e}"))?;

    // Build format parameters for the stream.
    let obj = Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: pw::spa::param::ParamType::EnumFormat.as_raw(),
        properties: vec![
            Property {
                key: FormatProperties::MediaType.as_raw(),
                flags: PropertyFlags::empty(),
                value: Value::Id(Id(MediaType::Video.as_raw())),
            },
            Property {
                key: FormatProperties::MediaSubtype.as_raw(),
                flags: PropertyFlags::empty(),
                value: Value::Id(Id(MediaSubtype::Raw.as_raw())),
            },
            Property {
                key: FormatProperties::VideoFormat.as_raw(),
                flags: PropertyFlags::empty(),
                value: Value::Choice(ChoiceValue::Id(Choice(
                    ChoiceFlags::empty(),
                    ChoiceEnum::Enum {
                        default: Id(VideoFormat::BGRx.as_raw()),
                        alternatives: vec![
                            Id(VideoFormat::BGRx.as_raw()),
                            Id(VideoFormat::RGBA.as_raw()),
                            Id(VideoFormat::RGBx.as_raw()),
                        ],
                    },
                ))),
            },
        ],
    };

    // Serialize the pod object into a buffer.
    let value = Value::Object(obj);
    let mut params_buf = vec![0u8; 1024];
    let (written, _) = PodSerializer::serialize(std::io::Cursor::new(&mut params_buf[..]), &value)
        .map_err(|e| format!("pod serialize: {e:?}"))?;
    let pod_bytes_len = written.position() as usize;

    // Create the stream.
    let stream = pw::stream::Stream::new(
        &core,
        "rinch-screen-capture",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )
    .map_err(|e| format!("Stream::new: {e}"))?;

    // Track negotiated format.
    let format_info = Arc::new(std::sync::Mutex::new(FormatInfo::default()));
    let format_info_clone = format_info.clone();

    // Set up frame callback.
    // The listener's callbacks and the loop's timer run on this thread, the
    // loop's, so they share the delivery, the throttle and a held frame
    // through `Rc`.
    let capture_start = std::time::Instant::now();
    let throttle = Rc::new(RefCell::new(throttle::Throttle::new(max_fps)));
    let tick = throttle.borrow().tick();
    let held: Rc<RefCell<Option<Held>>> = Rc::default();
    let delivery = Rc::new(RefCell::new(delivery));
    let send = {
        let throttle = throttle.clone();
        let delivery = delivery.clone();
        move |rgba: Vec<u8>, info: &FormatInfo, now: std::time::Instant| {
            throttle.borrow_mut().delivered(now);
            delivery.borrow_mut().deliver(VideoFrame {
                data: rgba,
                width: info.width,
                height: info.height,
                timestamp_us: capture_start.elapsed().as_micros() as u64,
            });
        }
    };
    let send = Rc::new(send);
    let (process_held, process_send, process_throttle) =
        (held.clone(), send.clone(), throttle.clone());
    let gone_state = gone.clone();

    let _listener = stream
        .add_local_listener_with_user_data(())
        .state_changed(move |_, _, old, new| {
            debug!("PipeWire stream state: {old:?} -> {new:?}");
            if leaves_the_graph(&new) {
                gone_state.store(true, Ordering::Release);
            }
        })
        .param_changed(move |_, _, id, pod| {
            if id != pw::spa::param::ParamType::Format.as_raw() {
                return;
            }
            if let Some(pod) = pod
                && let Ok(info) = parse_video_format(pod)
            {
                debug!(
                    "negotiated format: {}x{} {:?}",
                    info.width, info.height, info.format
                );
                *format_info_clone.lock().unwrap() = info;
            }
        })
        .process(move |stream, _| {
            if let Some(mut buffer) = stream.dequeue_buffer() {
                let datas = buffer.datas_mut();
                if datas.is_empty() {
                    return;
                }

                let data = &mut datas[0];
                let chunk = data.chunk();
                let size = chunk.size() as usize;
                let stride = chunk.stride();
                let offset = chunk.offset() as usize;
                if size == 0 {
                    return;
                }
                let Some(raw) = data.data() else { return };
                let info = format_info.lock().unwrap().clone();
                if info.width == 0 || info.height == 0 {
                    return;
                }
                let Some(bytes) = raw.get(offset..offset.saturating_add(size)) else {
                    return;
                };
                // At most `max_fps`. A buffer that comes too soon is held,
                // not dropped: it may be the last before the screen goes
                // still (`throttle.rs`). The timer below delivers it.
                let now = std::time::Instant::now();
                if !process_throttle.borrow().due(now) {
                    // The newest wins; its buffer is reused, not reallocated.
                    let mut held = process_held.borrow_mut();
                    let h = held.get_or_insert_with(Held::default);
                    h.bytes.clear();
                    h.bytes.extend_from_slice(bytes);
                    (h.info, h.stride) = (info, stride);
                    return;
                }
                process_held.borrow_mut().take();
                let rgba = convert_to_rgba(bytes, &info, stride);
                if !rgba.is_empty() {
                    process_send(rgba, &info, now);
                }
            }
        })
        .register()
        .map_err(|e| format!("listener register: {e}"))?;

    // Connect the stream to the portal's PipeWire node.
    let pod_ref = pw::spa::pod::Pod::from_bytes(&params_buf[..pod_bytes_len])
        .ok_or("failed to create Pod from serialized bytes")?;

    stream
        .connect(
            pw::spa::utils::Direction::Input,
            Some(node_id),
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
            &mut [pod_ref],
        )
        .map_err(|e| format!("stream connect: {e}"))?;

    debug!("PipeWire stream connected, starting capture loop");

    // Run the main loop until stopped.
    let mainloop_weak = mainloop.downgrade();
    let stop_ref = stop as *const AtomicBool;

    // Check the stop flag, and deliver a held frame whose turn has come,
    // periodically via a timer.
    let timer = mainloop.loop_().add_timer(move |_| {
        let now = std::time::Instant::now();
        if held.borrow().is_some() && throttle.borrow().due(now) {
            let frame = held.borrow_mut().take();
            if let Some(Held {
                bytes,
                info,
                stride,
            }) = frame
            {
                let rgba = convert_to_rgba(&bytes, &info, stride);
                if !rgba.is_empty() {
                    send(rgba, &info, now);
                }
            }
        }
        let stop = unsafe { &*stop_ref };
        if (stop.load(Ordering::Relaxed) || gone.load(Ordering::Acquire))
            && let Some(ml) = mainloop_weak.upgrade()
        {
            ml.quit();
        }
    });

    timer.update_timer(Some(tick), Some(tick));

    mainloop.run();

    debug!("PipeWire main loop exited, signaling session close");

    // Signal the portal runtime to close the session via ashpd's D-Bus connection.
    let _ = session_close.send(());

    Ok(())
}

/// Negotiated video format info.
#[derive(Debug, Clone, Default)]
struct FormatInfo {
    width: u32,
    height: u32,
    format: NegotiatedFormat,
}

#[derive(Debug, Clone, Default)]
#[allow(clippy::upper_case_acronyms)]
enum NegotiatedFormat {
    #[default]
    Unknown,
    BGRx,
    RGBA,
    RGBx,
}

/// A buffer the throttle held back: a copy of its bytes, as they were.
#[derive(Default)]
struct Held {
    bytes: Vec<u8>,
    info: FormatInfo,
    stride: i32,
}

/// Parse the negotiated video format from a SPA pod.
fn parse_video_format(pod: &pipewire::spa::pod::Pod) -> Result<FormatInfo, String> {
    use pipewire::spa::param::format::FormatProperties;
    use pipewire::spa::param::video::VideoFormat;
    use pipewire::spa::pod::Value;
    use pipewire::spa::pod::deserialize::PodDeserializer;

    let mut info = FormatInfo::default();

    if let Ok((_, Value::Object(obj))) = PodDeserializer::deserialize_from::<Value>(pod.as_bytes())
    {
        for prop in &obj.properties {
            match prop.key {
                k if k == FormatProperties::VideoFormat.as_raw() => {
                    if let Value::Id(id) = &prop.value {
                        info.format = match id.0 {
                            x if x == VideoFormat::BGRx.as_raw() => NegotiatedFormat::BGRx,
                            x if x == VideoFormat::RGBA.as_raw() => NegotiatedFormat::RGBA,
                            x if x == VideoFormat::RGBx.as_raw() => NegotiatedFormat::RGBx,
                            _ => NegotiatedFormat::Unknown,
                        };
                    }
                }
                k if k == FormatProperties::VideoSize.as_raw() => {
                    if let Value::Rectangle(r) = &prop.value {
                        info.width = r.width;
                        info.height = r.height;
                    }
                }
                _ => {}
            }
        }
    }

    Ok(info)
}

/// Whether a stream state means the source is gone for good: the node was
/// removed (the share was stopped) or the stream failed.
fn leaves_the_graph(state: &pipewire::stream::StreamState) -> bool {
    use pipewire::stream::StreamState;
    matches!(state, StreamState::Unconnected | StreamState::Error(_))
}

/// Convert raw pixel data to RGBA based on the negotiated format. `stride`
/// is the chunk's bytes per row (0 or less than a row: tightly packed); a
/// window's buffer often pads its rows.
fn convert_to_rgba(raw: &[u8], info: &FormatInfo, stride: i32) -> Vec<u8> {
    let (w, h) = (info.width as usize, info.height as usize);
    let row = w * 4;
    let stride = usize::try_from(stride).unwrap_or(0).max(row);
    if h == 0 || raw.len() < stride * (h - 1) + row {
        return Vec::new();
    }
    let mut rgba = Vec::with_capacity(row * h);
    for y in 0..h {
        let src = &raw[y * stride..y * stride + row];
        match info.format {
            NegotiatedFormat::RGBA => rgba.extend_from_slice(src),
            // BGRx (and an unknown format, read as the portal's default):
            // swap B and R; the x byte is padding, not alpha.
            NegotiatedFormat::BGRx | NegotiatedFormat::Unknown => {
                for px in src.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                }
            }
            NegotiatedFormat::RGBx => {
                for px in src.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipewire::stream::StreamState;

    fn info(format: NegotiatedFormat) -> FormatInfo {
        FormatInfo {
            width: 2,
            height: 2,
            format,
        }
    }

    #[test]
    fn padded_rows_are_read_by_their_stride() {
        // Two BGRx pixels a row, rows padded to 12 bytes (4 of junk).
        let raw = [
            1, 2, 3, 0, 4, 5, 6, 0, 99, 99, 99, 99, //
            7, 8, 9, 0, 10, 11, 12, 0, 99, 99, 99, 99,
        ];
        let got = convert_to_rgba(&raw, &info(NegotiatedFormat::BGRx), 12);
        assert_eq!(
            got,
            [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]
        );
        // The last row need not carry its padding.
        assert_eq!(
            convert_to_rgba(&raw[..20], &info(NegotiatedFormat::BGRx), 12).len(),
            16
        );
        // Short of the last row: nothing.
        assert!(convert_to_rgba(&raw[..19], &info(NegotiatedFormat::BGRx), 12).is_empty());
    }

    #[test]
    fn a_zero_stride_is_tightly_packed() {
        let raw: Vec<u8> = (0..16).collect();
        assert_eq!(convert_to_rgba(&raw, &info(NegotiatedFormat::RGBA), 0), raw);
        let x = convert_to_rgba(&raw, &info(NegotiatedFormat::RGBx), 0);
        assert_eq!(&x[..4], &[0, 1, 2, 255]);
    }

    #[test]
    fn only_a_gone_stream_ends_the_share() {
        assert!(leaves_the_graph(&StreamState::Unconnected));
        assert!(leaves_the_graph(&StreamState::Error("node removed".into())));
        for live in [
            StreamState::Connecting,
            StreamState::Paused,
            StreamState::Streaming,
        ] {
            assert!(!leaves_the_graph(&live));
        }
    }
}
