//! The `launch_app` tool: build, start and connect to an app, keeping the tail
//! of its stderr for when it fails to start.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::{ErrorData as McpError, tool, tool_router};
use std::sync::Mutex;

use super::RinchMcpServer;
use super::params::LaunchAppParams;
use crate::client::DebugClient;
use crate::discovery;

#[tool_router(router = launch_router, vis = "pub(super)")]
impl RinchMcpServer {
    #[tool(
        description = "Launch a rinch application via cargo run. Waits for it to register with the debug server, then auto-connects."
    )]
    async fn launch_app(
        &self,
        params: Parameters<LaunchAppParams>,
    ) -> Result<CallToolResult, McpError> {
        use std::process::Command;

        let package = &params.0.package;

        // Collect extra args, filtering out --release (we always add it ourselves)
        let extra_args: Vec<&str> = params
            .0
            .extra_args
            .as_deref()
            .unwrap_or("")
            .split_whitespace()
            .filter(|a| *a != "--release")
            .collect();

        // Step 1: Build first so we can report compilation errors and not waste
        // the connection timeout waiting for a build.
        let mut build_cmd = Command::new("cargo");
        build_cmd
            .arg("build")
            .arg("--release")
            .arg("-p")
            .arg(package);
        for arg in &extra_args {
            build_cmd.arg(arg);
        }

        match build_cmd.output() {
            Ok(output) if !output.status.success() => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                // Trim to last 2000 chars to avoid huge error messages
                let trimmed = if stderr.len() > 2000 {
                    &stderr[stderr.len() - 2000..]
                } else {
                    &stderr
                };
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "Build failed for {}:\n{}",
                    package, trimmed
                ))]));
            }
            Err(e) => {
                return Ok(CallToolResult::error(vec![Content::text(format!(
                    "Failed to run cargo build: {}",
                    e
                ))]));
            }
            _ => {} // build succeeded
        }

        // Step 2: Run the built binary directly (not via cargo run) so that the
        // PID we track is the actual application process.
        let binary_name = package;
        let binary_path = std::env::current_dir()
            .unwrap_or_default()
            .join("target/release")
            .join(binary_name);

        let mut cmd = if binary_path.exists() {
            Command::new(&binary_path)
        } else {
            // Fallback: use cargo run (binary name may differ from package name)
            let mut c = Command::new("cargo");
            c.arg("run").arg("--release").arg("-p").arg(package);
            for arg in &extra_args {
                c.arg(arg);
            }
            c
        };

        // Set env to enable debug
        cmd.env("RINCH_DEBUG", "1");

        // Forward DISPLAY for headless environments (Xvfb)
        if let Ok(display) = std::env::var("DISPLAY") {
            cmd.env("DISPLAY", display);
        }

        // Capture stderr so we can report runtime errors; stdout not needed
        cmd.stdout(std::process::Stdio::null());
        cmd.stderr(std::process::Stdio::piped());

        match cmd.spawn() {
            Ok(mut child) => {
                let pid = child.id();
                // Read the app's stderr for as long as it runs, keeping the
                // tail for an early-exit report. A pipe nobody reads fills at
                // 64 KiB and then blocks the app's next log line (#2482: the
                // desktop shell logs to stderr).
                let stderr_tail = child.stderr.take().map(StderrTail::spawn);

                // Store the child process handle
                self.spawned_processes.lock().unwrap().insert(pid, child);

                // Snapshot existing apps before we start polling so we can detect
                // new registrations even if the PID doesn't match (cargo run case).
                let pre_apps: std::collections::HashSet<u32> =
                    discovery::list_apps().iter().map(|a| a.pid).collect();

                // Wait for the app to register with debug server (poll for up to 15 seconds)
                for _ in 0..30 {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

                    // Check if the process exited early (build error, crash, etc.)
                    {
                        let mut procs = self.spawned_processes.lock().unwrap();
                        if let Some(child) = procs.get_mut(&pid)
                            && let Ok(Some(status)) = child.try_wait()
                        {
                            let stderr_msg = stderr_tail
                                .as_ref()
                                .map(|t| t.finish(std::time::Duration::from_secs(1)))
                                .unwrap_or_default();
                            let trimmed = tail_chars(&stderr_msg, 2000);
                            procs.remove(&pid);
                            return Ok(CallToolResult::error(vec![Content::text(format!(
                                "{} exited with {} before connecting.\n{}",
                                package, status, trimmed
                            ))]));
                        }
                    }

                    let apps = discovery::list_apps();

                    // Try exact PID match first (direct binary execution)
                    if let Some(app) = apps.iter().find(|a| a.pid == pid)
                        && let Ok(c) = DebugClient::connect(app.port, app.token.as_deref())
                    {
                        let msg = format!(
                            "Launched {} (PID {}) and connected on port {}",
                            c.app_name, pid, app.port
                        );
                        *self.client.lock().unwrap() = Some(c);
                        return Ok(CallToolResult::success(vec![Content::text(msg)]));
                    }

                    // Also check for any newly registered app (cargo run gives child
                    // processes a different PID than the cargo wrapper we spawned)
                    for app in &apps {
                        if !pre_apps.contains(&app.pid)
                            && let Ok(c) = DebugClient::connect(app.port, app.token.as_deref())
                        {
                            let msg = format!(
                                "Launched {} (PID {}) and connected on port {}",
                                c.app_name, app.pid, app.port
                            );
                            *self.client.lock().unwrap() = Some(c);
                            return Ok(CallToolResult::success(vec![Content::text(msg)]));
                        }
                    }
                }

                Ok(CallToolResult::success(vec![Content::text(format!(
                    "Launched {} (PID {}) but could not auto-connect within 15s. The app may not have debug enabled. Use 'list_apps' to check.",
                    package, pid
                ))]))
            }
            Err(e) => Ok(CallToolResult::error(vec![Content::text(format!(
                "Failed to launch {}: {}",
                package, e
            ))])),
        }
    }
}

/// Drains a child's stderr on a thread of its own, keeping the last
/// [`StderrTail::KEEP`] bytes.
struct StderrTail {
    tail: std::sync::Arc<Mutex<std::collections::VecDeque<u8>>>,
    done: std::sync::mpsc::Receiver<()>,
}

impl StderrTail {
    const KEEP: usize = 8 * 1024;

    fn spawn(mut stderr: impl std::io::Read + Send + 'static) -> Self {
        let tail = std::sync::Arc::new(Mutex::new(std::collections::VecDeque::new()));
        let (done_tx, done) = std::sync::mpsc::channel();
        let sink = tail.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match stderr.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut t = sink.lock().unwrap();
                        t.extend(&buf[..n]);
                        let over = t.len().saturating_sub(Self::KEEP);
                        t.drain(..over);
                    }
                }
            }
            let _ = done_tx.send(());
        });
        Self { tail, done }
    }

    /// The tail so far, after waiting up to `wait` for the stream to end (a
    /// process that exited may still have unread output in the pipe).
    fn finish(&self, wait: std::time::Duration) -> String {
        let _ = self.done.recv_timeout(wait);
        let t = self.tail.lock().unwrap();
        String::from_utf8_lossy(&t.iter().copied().collect::<Vec<u8>>()).into_owned()
    }
}

/// The last `max` bytes of `s`, cut at a character boundary.
fn tail_chars(s: &str, max: usize) -> &str {
    let mut start = s.len().saturating_sub(max);
    while !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}

#[cfg(test)]
mod stderr_tail_tests;
