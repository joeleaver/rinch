//! The screen-sharing demo: a capture started and stopped from its button.

use rinch::prelude::*;
use rinch_screen_capture::{CaptureConfig, ScreenCapture};
use rinch_tabler_icons::{TablerIcon, TablerIconStyle, render_tabler_icon};
use std::sync::Arc;

// ── Screen Sharing Demo ─────────────────────────────────────────────────────

#[component]
pub(super) fn ScreenShareDemo() -> NodeHandle {
    let sharing = Signal::new(false);
    let status = Signal::new(String::new());
    let screen_surface = create_render_surface();

    // Hold the capture handle + pipe so they stay alive while sharing.
    // Use Arc<Mutex> so the background thread can store them.
    let capture_handle: Arc<std::sync::Mutex<Option<ScreenCapture>>> =
        Arc::new(std::sync::Mutex::new(None));
    let pipe_handle: Arc<std::sync::Mutex<Option<rinch_av::VideoPipe>>> =
        Arc::new(std::sync::Mutex::new(None));

    let writer = screen_surface.writer();
    let capture_ref = capture_handle.clone();
    let pipe_ref = pipe_handle.clone();

    let toggle = Callback::new(move || {
        if sharing.get() {
            // Stop: drop capture + pipe
            pipe_ref.lock().unwrap().take();
            capture_ref.lock().unwrap().take();
            sharing.set(false);
            status.set("Stopped".into());
        } else {
            status.set("Opening screen picker...".into());

            // ScreenCapture::start blocks for the portal dialog, so run on
            // a background thread. Once we have the capture, pipe frames to
            // the RenderSurface writer from the capture thread.
            let sharing_sig = sharing;
            let status_sig = status;
            let writer = writer.clone();
            let capture_ref = capture_ref.clone();
            let pipe_ref = pipe_ref.clone();

            // On WASM, ScreenCapture::start() handles async internally,
            // so no thread spawn needed. On desktop, use a thread to avoid
            // blocking the UI while the portal dialog is open.
            let start_capture = move || match ScreenCapture::start(CaptureConfig::default()) {
                Ok(capture) => {
                    let pipe = capture.video_track().pipe_to(move |frame| {
                        writer.submit_frame(&frame.data, frame.width, frame.height);
                    });
                    *pipe_ref.lock().unwrap() = Some(pipe);
                    *capture_ref.lock().unwrap() = Some(capture);
                    sharing_sig.send(true);
                    status_sig.send("Sharing".into());
                }
                Err(rinch_screen_capture::CaptureError::Cancelled) => {
                    status_sig.send("Cancelled".into());
                }
                Err(e) => {
                    status_sig.send(format!("Error: {e}"));
                }
            };
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::spawn(start_capture);
            #[cfg(target_arch = "wasm32")]
            start_capture();
        }
    });

    rsx! {
        Paper { p: "0", radius: "lg", with_border: true,
            style: "overflow: hidden;",

            // Screen capture preview
            div { style: "position: relative; width: 100%; height: 400px; background: var(--rinch-color-body);",
                RenderSurface {
                    surface: Some(screen_surface),
                    style: "width: 100%; height: 100%;",
                }

                // Placeholder overlay when not sharing
                if !sharing.get() {
                    div { style: "position: absolute; inset: 0; display: flex; align-items: center; justify-content: center;",
                        div { style: "display: flex; flex-direction: column; align-items: center; gap: 12px;",
                            div { style: "width: 80px; height: 80px; border-radius: 50%; background: var(--rinch-color-default); display: flex; align-items: center; justify-content: center;",
                                div { style: "width: 36px; height: 36px; color: var(--rinch-color-dimmed);",
                                    {render_tabler_icon(__scope, TablerIcon::ScreenShare, TablerIconStyle::Outline)}
                                }
                            }
                            Text { size: "sm", color: "dimmed", "Click below to share your screen" }
                        }
                    }
                }
            }

            // Toolbar
            div { style: "padding: 12px 16px; display: flex; align-items: center; gap: 12px; background: var(--rinch-color-body);",
                Button {
                    variant: {|| if sharing.get() { "filled" } else { "light" }},
                    color: {|| if sharing.get() { "red" } else { "blue" }},
                    onclick: toggle.clone(),
                    {render_tabler_icon(__scope, TablerIcon::ScreenShare, TablerIconStyle::Outline)}
                    {|| if sharing.get() { " Stop Sharing" } else { " Share Screen" }}
                }

                Text { size: "sm", color: "dimmed", {|| status.get()} }
            }
        }
    }
}
