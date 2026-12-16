//! The tools that read the connected app: screenshots, the DOM, styles, text
//! geometry and performance counters.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::{ErrorData as McpError, tool, tool_router};

use super::RinchMcpServer;
use super::params::{
    CaretPositionParams, DomTreeParams, GlyphBoundsParams, NodeIdParams, PerfStatsParams,
    SelectorParams,
};
use crate::client::{DebugCommandKind, DebugResult};

#[tool_router(router = inspect_router, vis = "pub(super)")]
impl RinchMcpServer {
    #[tool(
        description = "Take a screenshot of the rinch application window. Returns a base64-encoded PNG image."
    )]
    async fn screenshot(&self) -> Result<CallToolResult, McpError> {
        match self.execute_command(DebugCommandKind::Screenshot) {
            Ok(DebugResult::Bytes { data }) => Ok(CallToolResult::success(vec![Content::image(
                data,
                "image/png",
            )])),
            Ok(DebugResult::Json { data }) => Ok(CallToolResult::success(vec![Content::text(
                data.to_string(),
            )])),
            Ok(DebugResult::Error { message }) => {
                Ok(CallToolResult::error(vec![Content::text(message)]))
            }
            Err(e) => Ok(CallToolResult::error(vec![Content::text(e)])),
        }
    }

    #[tool(
        description = "Get the DOM tree of the rinch application as JSON. Defaults to depth 3 — use max_depth to go deeper, root_id to scope to a subtree, or verbose:true to include each node's computed styles. Each node has `layout` (parent-relative box, == the node's own layout) and `absolute` (on-screen box). Pass `absolute.x`/`absolute.y` to click()/mouse_* — `layout` x/y are NOT screen coordinates."
    )]
    async fn dom_tree(
        &self,
        params: Parameters<DomTreeParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::DomTree {
            max_depth: params.0.max_depth,
            root_id: params.0.root_id,
            verbose: params.0.verbose.unwrap_or(false),
        })
        .await
    }

    #[tool(
        description = "Query DOM nodes (`<body>` and below) by CSS selector: any selector, e.g. `.panel .body`, `button.primary`, `[data-rid]`. Each result has `layout` (parent-relative box) and `absolute` (on-screen box) — pass `absolute.x`/`absolute.y` to click()/mouse_*, not `layout`."
    )]
    async fn query_selector(
        &self,
        params: Parameters<SelectorParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::QuerySelector {
            selector: params.0.selector,
        })
        .await
    }

    #[tool(
        description = "Get detailed information about a specific DOM node by ID (computed styles, display mode, geometry). Geometry is reported as `layout` (parent-relative box, == the node's own layout) and `absolute` (on-screen box). Pass `absolute.x`/`absolute.y` to click()/mouse_* — `layout` x/y are NOT screen coordinates."
    )]
    async fn get_node(&self, params: Parameters<NodeIdParams>) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::GetNode { id: params.0.id })
            .await
    }

    #[tool(description = "Get all text content within a DOM node subtree.")]
    async fn get_text_content(
        &self,
        params: Parameters<NodeIdParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::GetTextContent { id: params.0.id })
            .await
    }

    #[tool(
        description = "Get computed CSS styles for a specific DOM node. An SVG element also lists its paint and geometry properties (fill, stroke, stroke_width, stroke_dasharray, stroke_dashoffset, cx, r, d, ...) in their CSS spelling, a running transition's current value included."
    )]
    async fn get_computed_styles(
        &self,
        params: Parameters<NodeIdParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::GetComputedStyles { id: params.0.id })
            .await
    }

    #[tool(
        description = "Get the app's performance counters: style cascades, Parley shapes, IFC setup passes, Taffy computes, full repaints by reason, dirty-region area, Vello clip and layer tiles (vello_clip_tiles, an estimate; 0 on a software frame), images painted (image_draws: one per <img> and background-image layer drawn, either painter), hit-test visits, effect runs and phase timings. Returns last_frame (the last completed redraw), current_frame, total (since the last reset), frames and prepared_frames for the main window, and windows: one entry per open window (window id, main, title, app_id, output, output_id, frames, prepared_frames, last_frame, total), the main one first; a windowless app reports only windows. Each window's effect_runs, signal_notifies and rerender_events_queued are its own document's; work under no document is under pass (passes, last_pass, total) when the app has several windows, and on the only window's frames otherwise. Pass reset: true to zero them after reading, then drive the app and call again to measure one interaction."
    )]
    async fn perf_stats(
        &self,
        params: Parameters<PerfStatsParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::PerfStats {
            reset: params.0.reset,
        })
        .await
    }

    #[tool(description = "Wait for the next render frame.")]
    async fn wait_frame(&self) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::WaitFrame).await
    }

    #[tool(
        description = "Get the screen position (x, y) of a text caret at a given byte offset in a node, in logical (CSS) pixels like `absolute` and the input tools — multiply by the scale factor to find it in a screenshot"
    )]
    async fn get_caret_position(
        &self,
        params: Parameters<CaretPositionParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::GetCaretPosition {
            node_id: params.0.node_id,
            byte_offset: params.0.byte_offset as usize,
        })
        .await
    }

    #[tool(
        description = "Get the bounding box of the glyph cluster at a given byte offset in a node, in logical (CSS) pixels like `absolute` and the input tools — multiply by the scale factor to find it in a screenshot"
    )]
    async fn get_glyph_bounds(
        &self,
        params: Parameters<GlyphBoundsParams>,
    ) -> Result<CallToolResult, McpError> {
        self.forward_json_command(DebugCommandKind::GetGlyphBounds {
            node_id: params.0.node_id,
            byte_offset: params.0.byte_offset as usize,
        })
        .await
    }
}
