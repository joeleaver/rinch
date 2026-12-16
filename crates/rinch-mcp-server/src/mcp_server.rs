use rmcp::handler::server::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::{ErrorData as McpError, tool, tool_handler, tool_router};
use std::collections::HashMap;
use std::sync::Mutex;

use crate::client::{DebugClient, DebugCommandKind, DebugResult};
use crate::discovery;

mod input;
mod inspect;
mod launch;
mod params;

use params::ConnectParams;

#[derive(Clone)]
pub struct RinchMcpServer {
    client: std::sync::Arc<Mutex<Option<DebugClient>>>,
    tool_router: ToolRouter<Self>,
    spawned_processes: std::sync::Arc<Mutex<HashMap<u32, std::process::Child>>>,
}

#[tool_router]
impl RinchMcpServer {
    pub fn new() -> Self {
        Self {
            client: std::sync::Arc::new(Mutex::new(None)),
            tool_router: Self::tool_router()
                + Self::inspect_router()
                + Self::input_router()
                + Self::launch_router(),
            spawned_processes: std::sync::Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Ensure we have a connection, auto-connecting if needed
    fn ensure_connected(&self) -> Result<(), String> {
        let mut client = self.client.lock().unwrap();
        if client.is_some() {
            return Ok(());
        }

        let apps = discovery::list_apps();
        if apps.is_empty() {
            return Err("No rinch applications found. Make sure your app is built with rinch's `debug` feature, is running, and was started with RINCH_DEBUG=1 (the debug interface is off otherwise; launch_app sets it).".into());
        }
        if apps.len() == 1 {
            let app = &apps[0];
            let c = DebugClient::connect(app.port, app.token.as_deref())?;
            tracing::info!("Auto-connected to {} (PID {})", c.app_name, c.pid);
            *client = Some(c);
            return Ok(());
        }

        Err(format!(
            "Multiple rinch apps found. Use the 'connect' tool to choose one:\n{}",
            apps.iter()
                .map(|a| format!("  - {} (PID {}, port {})", a.app_name, a.pid, a.port))
                .collect::<Vec<_>>()
                .join("\n")
        ))
    }

    fn execute_command(&self, cmd: DebugCommandKind) -> Result<DebugResult, String> {
        self.ensure_connected()?;
        let client = self.client.lock().unwrap();
        client.as_ref().unwrap().execute(cmd)
    }

    #[tool(description = "List all running rinch applications that have debug enabled.")]
    async fn list_apps(&self) -> Result<CallToolResult, McpError> {
        let apps = discovery::list_apps();
        if apps.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text(
                "No rinch applications found. Make sure your app is built with rinch's `debug` feature, is running, and was started with RINCH_DEBUG=1 (the debug interface is off otherwise; launch_app sets it).",
            )]));
        }
        let info: Vec<serde_json::Value> = apps
            .iter()
            .map(|a| {
                serde_json::json!({
                    "app_name": a.app_name,
                    "pid": a.pid,
                    "port": a.port,
                    "started_at": a.started_at,
                    // #2481: an app from before it takes no token, so any
                    // local user can drive it.
                    "access": if a.token.is_some() {
                        "this user only (token)"
                    } else {
                        "any local user (rinch from before #2481)"
                    },
                })
            })
            .collect();
        let text = serde_json::to_string_pretty(&info).unwrap();
        Ok(CallToolResult::success(vec![Content::text(text)]))
    }

    #[tool(description = "Connect to a specific rinch application by name or PID.")]
    async fn connect(&self, params: Parameters<ConnectParams>) -> Result<CallToolResult, McpError> {
        let apps = discovery::list_apps();
        if apps.is_empty() {
            return Ok(CallToolResult::error(vec![Content::text(
                "No rinch applications found. An app needs rinch's `debug` feature and RINCH_DEBUG=1 at start (launch_app sets it).",
            )]));
        }

        let target = params.0.target;
        let app = if let Some(ref t) = target {
            // Try PID first, then name
            let by_pid = t
                .parse::<u32>()
                .ok()
                .and_then(|pid| apps.iter().find(|a| a.pid == pid));
            let found = by_pid.or_else(|| apps.iter().find(|a| a.app_name == *t));
            match found {
                Some(a) => a,
                None => {
                    return Ok(CallToolResult::error(vec![Content::text(format!(
                        "No app matching '{}' found",
                        t
                    ))]));
                }
            }
        } else if apps.len() == 1 {
            &apps[0]
        } else {
            return Ok(CallToolResult::error(vec![Content::text(
                "Multiple apps running. Specify a target name or PID.",
            )]));
        };

        match DebugClient::connect(app.port, app.token.as_deref()) {
            Ok(c) => {
                let msg = format!("Connected to {} (PID {})", c.app_name, c.pid);
                *self.client.lock().unwrap() = Some(c);
                Ok(CallToolResult::success(vec![Content::text(msg)]))
            }
            Err(e) => Ok(CallToolResult::error(vec![Content::text(e)])),
        }
    }

    #[tool(description = "Close the connected rinch application. The app will exit gracefully.")]
    async fn close_app(&self) -> Result<CallToolResult, McpError> {
        // Get the connected app's PID before we clear the client
        let pid = {
            let client = self.client.lock().unwrap();
            client.as_ref().map(|c| c.pid)
        };

        // Try graceful TCP close first
        let tcp_result = self.execute_command(DebugCommandKind::CloseApp);

        // Clear the client connection
        *self.client.lock().unwrap() = None;

        // Give the app a moment to exit gracefully
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;

        // Kill and reap the spawned process if we launched it
        if let Some(pid) = pid {
            let mut procs = self.spawned_processes.lock().unwrap();
            if let Some(mut child) = procs.remove(&pid) {
                match child.try_wait() {
                    Ok(Some(_)) => {} // Already exited
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait(); // Reap zombie
                    }
                }
            }
        }

        match tcp_result {
            Ok(DebugResult::Json { data }) => Ok(CallToolResult::success(vec![Content::text(
                format!("App closed: {}", data),
            )])),
            Ok(DebugResult::Error { message }) => {
                Ok(CallToolResult::error(vec![Content::text(message)]))
            }
            Err(_) => Ok(CallToolResult::success(vec![Content::text("App closed")])),
            _ => Ok(CallToolResult::success(vec![Content::text("App closed")])),
        }
    }

    #[tool(
        description = "Disconnect from the currently connected rinch application without closing it."
    )]
    async fn disconnect(&self) -> Result<CallToolResult, McpError> {
        let mut client = self.client.lock().unwrap();
        if client.is_some() {
            *client = None;
            Ok(CallToolResult::success(vec![Content::text(
                "Disconnected from app.",
            )]))
        } else {
            Ok(CallToolResult::success(vec![Content::text(
                "No app connected.",
            )]))
        }
    }
}

impl RinchMcpServer {
    async fn forward_json_command(
        &self,
        cmd: DebugCommandKind,
    ) -> Result<CallToolResult, McpError> {
        match self.execute_command(cmd) {
            Ok(DebugResult::Json { data }) => {
                let text = serde_json::to_string_pretty(&data).unwrap_or_else(|_| data.to_string());
                Ok(CallToolResult::success(vec![Content::text(text)]))
            }
            Ok(DebugResult::Bytes { data }) => Ok(CallToolResult::success(vec![Content::text(
                format!("<{} bytes>", data.len()),
            )])),
            Ok(DebugResult::Error { message }) => {
                Ok(CallToolResult::error(vec![Content::text(message)]))
            }
            Err(e) => Ok(CallToolResult::error(vec![Content::text(e)])),
        }
    }
}

#[tool_handler]
impl rmcp::ServerHandler for RinchMcpServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            instructions: Some(
                "Rinch debug server - inspect DOM, take screenshots, inject input into any running rinch application".into(),
            ),
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            ..Default::default()
        }
    }
}

impl Drop for RinchMcpServer {
    fn drop(&mut self) {
        let mut procs = self.spawned_processes.lock().unwrap();
        for (pid, mut child) in procs.drain() {
            tracing::info!("Cleaning up spawned process {}", pid);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
