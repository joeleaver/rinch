//! The debug server inside an embedded context: attaching it, and the
//! screenshot requests it hands the host.

use super::*;

/// A pending screenshot request from the debug server.
///
/// Returned by [`RinchContext::process_debug_commands`]. Call
/// [`respond`](ScreenshotRequest::respond) with the captured pixel data.
#[cfg(feature = "debug")]
pub struct ScreenshotRequest {
    response_tx: std::sync::mpsc::Sender<rinch_debug::DebugResult>,
}

#[cfg(feature = "debug")]
impl ScreenshotRequest {
    /// Send a successful screenshot (raw RGBA pixels → PNG encoded internally).
    pub fn respond(self, width: u32, height: u32, rgba: Vec<u8>) {
        use base64::Engine;
        let png_bytes = crate::shell::screenshot::encode_png(&rgba, width, height);
        let _ = self.response_tx.send(rinch_debug::DebugResult::Bytes {
            data: base64::engine::general_purpose::STANDARD.encode(&png_bytes),
        });
    }

    /// Send an error response.
    pub fn fail(self, message: String) {
        let _ = self
            .response_tx
            .send(rinch_debug::DebugResult::Error { message });
    }
}

#[cfg(feature = "debug")]
impl RinchContext {
    /// Attach the debug server for MCP tool integration.
    ///
    /// The `notify` callback is invoked (from a background thread) when a
    /// debug command arrives. Use it to wake the event loop so commands are
    /// processed promptly. In polling game loops this can be a no-op.
    pub fn attach_debug(
        &mut self,
        app_name: &str,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<()> {
        let (server, rx) = rinch_debug::attach(app_name, notify)?;
        self.app._debug_server = Some(server);
        self.app.debug_cmd_rx = Some(rx);
        Ok(())
    }

    /// Process pending debug commands.
    ///
    /// Non-screenshot commands (DOM queries, clicks, typing, etc.) are
    /// handled internally. Screenshot requests are returned so the game
    /// can capture the composited frame and respond via
    /// [`ScreenshotRequest::respond`].
    ///
    /// Call this once per frame, after rendering but before presenting.
    ///
    /// Inside a batch, one that has commands to run ends the batch so far, as
    /// [`update`](Self::update) does: a command sees what the one before it
    /// wrote (#3987).
    pub fn process_debug_commands(&mut self) -> Vec<ScreenshotRequest> {
        let Some(rx) = self.app.debug_cmd_rx.take() else {
            return Vec::new();
        };

        let mut pending = Vec::new();
        while let Ok(cmd) = rx.0.try_recv() {
            pending.push(cmd);
        }

        let mut screenshots = Vec::new();
        if !pending.is_empty() {
            rinch_core::reactive::outside_batch(|| self.run_commands(pending, &mut screenshots));
        }

        self.app.debug_cmd_rx = Some(rx);
        screenshots
    }

    /// Run `pending`, leaving the screenshots to the host.
    fn run_commands(
        &mut self,
        pending: Vec<rinch_debug::DebugCommand>,
        screenshots: &mut Vec<ScreenshotRequest>,
    ) {
        use rinch_debug::DebugCommandKind;

        for cmd in pending {
            match cmd.kind {
                DebugCommandKind::Screenshot => {
                    screenshots.push(ScreenshotRequest {
                        response_tx: cmd.response_tx,
                    });
                }
                other => {
                    let mut actions = Vec::new();
                    let result = self.app.execute_debug_command(
                        other,
                        &mut actions,
                        self.scale_factor,
                        self.size,
                    );
                    if actions.contains(&AppAction::RequestRedraw) {
                        self.dirty.store(true, Ordering::Release);
                    }
                    let _ = cmd.response_tx.send(result);
                }
            }
        }
    }
}
