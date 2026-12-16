//! The tools that inject input into the connected app: pointer, scroll, file
//! drops and keys.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::{ErrorData as McpError, tool, tool_router};

use super::RinchMcpServer;
use super::params::{
    ClickParams, DropFilesParams, KeyDownParams, KeyPressParams, KeyUpParams, MouseDownParams,
    MouseMoveParams, MouseUpParams, ScrollParams, TypeTextParams, unknown_modifier_error,
};
use crate::client::DebugCommandKind;

#[tool_router(router = input_router, vis = "pub(super)")]
impl RinchMcpServer {
    #[tool(
        description = "Simulate a mouse click at the given screen coordinates. Use the `absolute.x`/`absolute.y` of a node from get_node/query_selector (its `layout` x/y are parent-relative, not screen coordinates). `modifiers` (e.g. [\"ctrl\"], [\"shift\"], [\"meta\"]) are held for the click and restored after it: a Ctrl/Cmd+click, Shift+click or Alt+click."
    )]
    async fn click(&self, params: Parameters<ClickParams>) -> Result<CallToolResult, McpError> {
        if let Some(err) = unknown_modifier_error(params.0.modifiers.as_deref().unwrap_or(&[])) {
            return Ok(err);
        }
        self.forward_json_command(DebugCommandKind::Click {
            x: params.0.x as f32,
            y: params.0.y as f32,
            button: params.0.button,
            modifiers: params.0.modifiers,
        })
        .await
    }

    #[tool(
        description = "Simulate a right-click (context menu click) at the given coordinates. Equivalent to click with button='right', and takes the same `modifiers`."
    )]
    async fn right_click(
        &self,
        params: Parameters<ClickParams>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(err) = unknown_modifier_error(params.0.modifiers.as_deref().unwrap_or(&[])) {
            return Ok(err);
        }
        self.forward_json_command(DebugCommandKind::Click {
            x: params.0.x as f32,
            y: params.0.y as f32,
            button: Some("right".to_string()),
            modifiers: params.0.modifiers,
        })
        .await
    }

    #[tool(
        description = "Simulate mouse movement to the given coordinates. Triggers hover effects."
    )]
    async fn mouse_move(
        &self,
        params: Parameters<MouseMoveParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::MouseMove {
            x: params.0.x as f32,
            y: params.0.y as f32,
        })
        .await
    }

    #[tool(
        description = "Simulate a mouse button press (without release) at the given coordinates. Use with mouse_move and mouse_up for drag operations. `modifiers` stay held until the next mouse_up, which restores the previous state (a Shift- or Alt-drag)."
    )]
    async fn mouse_down(
        &self,
        params: Parameters<MouseDownParams>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(err) = unknown_modifier_error(params.0.modifiers.as_deref().unwrap_or(&[])) {
            return Ok(err);
        }
        self.forward_json_command(DebugCommandKind::MouseDown {
            x: params.0.x as f32,
            y: params.0.y as f32,
            button: params.0.button,
            modifiers: params.0.modifiers,
        })
        .await
    }

    #[tool(
        description = "Simulate a mouse button release at the given coordinates. Use after mouse_down to complete a click or drag. Restores any modifiers the mouse_down set, after the release."
    )]
    async fn mouse_up(
        &self,
        params: Parameters<MouseUpParams>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(err) = unknown_modifier_error(params.0.modifiers.as_deref().unwrap_or(&[])) {
            return Ok(err);
        }
        self.forward_json_command(DebugCommandKind::MouseUp {
            x: params.0.x as f32,
            y: params.0.y as f32,
            button: params.0.button,
            modifiers: params.0.modifiers,
        })
        .await
    }

    #[tool(
        description = "Simulate a scroll wheel event at the given coordinates. `unit` is \"pixel\" (default; a trackpad, scrolls at once) or \"line\" (mouse-wheel notches, delta 1 = one notch). A line scroll glides to its target over about 200 ms, as a real mouse wheel does, so wait (wait_frame, or a short pause) before taking a screenshot or reading the offset; a pixel scroll has landed by the time the call returns."
    )]
    async fn scroll(&self, params: Parameters<ScrollParams>) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::Scroll {
            x: params.0.x as f32,
            y: params.0.y as f32,
            delta_x: params.0.delta_x,
            delta_y: params.0.delta_y,
            unit: params.0.unit,
        })
        .await
    }

    #[tool(
        description = "Drop files on the window at (x, y), as the OS delivers a file drop (desktop): a drag enter at the point (data-onfiledragenter, an editor's drop caret), then the drop — an editor that takes pictures claims image files, and data-onfiledrop (the paths) / data-ondropfiles (the files that exist) under the point get the rest, with the drop point in get_click_context(). Paths are passed through unchecked, so a missing file fails in the app's own read. Coordinates in logical px, as click."
    )]
    async fn drop_files(
        &self,
        params: Parameters<DropFilesParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::DropFiles {
            x: params.0.x as f32,
            y: params.0.y as f32,
            paths: params.0.paths,
        })
        .await
    }

    #[tool(description = "Simulate typing text into the rinch application.")]
    async fn type_text(
        &self,
        params: Parameters<TypeTextParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::TypeText {
            text: params.0.text,
        })
        .await
    }

    #[tool(
        description = "Simulate a key press (for special keys like arrows, Enter, Backspace, etc)."
    )]
    async fn key_press(
        &self,
        params: Parameters<KeyPressParams>,
    ) -> Result<CallToolResult, McpError> {
        // OR the `modifiers` array into the flat booleans (issue #152). Meta has
        // no flat boolean on the wire — it travels via the forwarded array.
        // Unknown names are rejected here, before anything reaches the app.
        let mut shift = params.0.shift;
        let mut ctrl = params.0.ctrl;
        let mut alt = params.0.alt;
        if let Some(err) = unknown_modifier_error(&params.0.modifiers) {
            return Ok(err);
        }
        for name in &params.0.modifiers {
            match name.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" => alt = true,
                _ => {}
            }
        }
        self.forward_json_command(DebugCommandKind::KeyPress {
            key: params.0.key,
            shift,
            ctrl,
            alt,
            modifiers: params.0.modifiers,
        })
        .await
    }

    #[tool(
        description = "Press a key WITHOUT releasing it. Use with key_up for keys that must stay held across other commands (checking whether a game still sees it held, a chord that ends on release). key_press is a complete press+release and is what you want for an ordinary keystroke."
    )]
    async fn key_down(
        &self,
        params: Parameters<KeyDownParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut shift = params.0.shift;
        let mut ctrl = params.0.ctrl;
        let mut alt = params.0.alt;
        if let Some(err) = unknown_modifier_error(&params.0.modifiers) {
            return Ok(err);
        }
        for name in &params.0.modifiers {
            match name.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" => alt = true,
                _ => {}
            }
        }
        self.forward_json_command(DebugCommandKind::KeyDown {
            key: params.0.key,
            shift,
            ctrl,
            alt,
            modifiers: params.0.modifiers,
        })
        .await
    }

    #[tool(
        description = "Release a key previously held with key_down. The key (and modifiers) should match the key_down call so the press and release pair up."
    )]
    async fn key_up(&self, params: Parameters<KeyUpParams>) -> Result<CallToolResult, McpError> {
        let mut shift = params.0.shift;
        let mut ctrl = params.0.ctrl;
        let mut alt = params.0.alt;
        if let Some(err) = unknown_modifier_error(&params.0.modifiers) {
            return Ok(err);
        }
        for name in &params.0.modifiers {
            match name.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" => alt = true,
                _ => {}
            }
        }
        self.forward_json_command(DebugCommandKind::KeyUp {
            key: params.0.key,
            shift,
            ctrl,
            alt,
            modifiers: params.0.modifiers,
        })
        .await
    }
}
