//! The tools' parameters, and the check of a `modifiers` array.

use rmcp::model::*;
use rmcp::schemars;
use serde::Deserialize;

use crate::client::ScrollUnit;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ConnectParams {
    /// App name or PID to connect to. Leave empty to auto-connect to the only running app.
    #[serde(default)]
    pub target: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SelectorParams {
    /// A CSS selector (any: `.a .b`, `button.primary`, `[attr=value]`, ...); a string that is not valid CSS is read as one tag, `.class`, `[attr]` or `[attr=value]`
    pub selector: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct NodeIdParams {
    /// The numeric node ID
    pub id: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DomTreeParams {
    /// Maximum depth to recurse (default: 3). Beyond this, children are collapsed to a count and list of IDs.
    pub max_depth: Option<u32>,
    /// Start from a specific node ID instead of the body element.
    pub root_id: Option<u64>,
    /// Include each node's computed styles (default: false).
    pub verbose: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ClickParams {
    /// X coordinate in pixels
    pub x: f64,
    /// Y coordinate in pixels
    pub y: f64,
    /// Mouse button: "left" (default), "right", or "middle"
    #[serde(default)]
    pub button: Option<String>,
    /// Modifiers held for this click, e.g. ["ctrl"] (a Ctrl+click) or
    /// ["shift"]. Same names as key_press: "ctrl"/"control", "shift",
    /// "alt"/"option", "meta"/"cmd"/"super". Set before the press, restored
    /// after the release. Omitted: whatever the app already holds.
    #[serde(default)]
    pub modifiers: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MouseMoveParams {
    /// X coordinate in pixels
    pub x: f64,
    /// Y coordinate in pixels
    pub y: f64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MouseDownParams {
    /// X coordinate in pixels
    pub x: f64,
    /// Y coordinate in pixels
    pub y: f64,
    /// Mouse button: "left" (default), "right", or "middle"
    #[serde(default)]
    pub button: Option<String>,
    /// Modifiers to hold from this press until the next mouse_up (which
    /// restores the previous state), e.g. ["shift"] for a Shift-drag. Same
    /// names as key_press. Omitted: whatever the app already holds.
    #[serde(default)]
    pub modifiers: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MouseUpParams {
    /// X coordinate in pixels
    pub x: f64,
    /// Y coordinate in pixels
    pub y: f64,
    /// Mouse button: "left" (default), "right", or "middle"
    #[serde(default)]
    pub button: Option<String>,
    /// Modifiers held for this release. Same names as key_press. Whether or
    /// not given, a mouse_up after a mouse_down with modifiers restores the
    /// state from before that press.
    #[serde(default)]
    pub modifiers: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ScrollParams {
    /// X coordinate where the scroll occurs
    pub x: f64,
    /// Y coordinate where the scroll occurs
    pub y: f64,
    /// Horizontal scroll delta (positive = right), in `unit`
    #[serde(default)]
    pub delta_x: f64,
    /// Vertical scroll delta (positive = scroll down, negative = scroll up), in `unit`
    pub delta_y: f64,
    /// `"pixel"` (default): a trackpad-style wheel that scrolls at once.
    /// `"line"`: mouse-wheel notches (1 = one notch), which glide.
    #[serde(default)]
    pub unit: ScrollUnit,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DropFilesParams {
    /// X coordinate of the drop point (logical px, as `click`)
    pub x: f64,
    /// Y coordinate of the drop point (logical px, as `click`)
    pub y: f64,
    /// File paths to drop, handed to the app verbatim (not checked to exist;
    /// a relative path is relative to the app's working directory). At least one.
    pub paths: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct TypeTextParams {
    /// The text to type
    pub text: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct KeyPressParams {
    /// Key name: ArrowUp, ArrowDown, ArrowLeft, ArrowRight, Home, End, Enter, Backspace, Delete
    pub key: String,
    /// Shift modifier
    #[serde(default)]
    pub shift: bool,
    /// Ctrl modifier
    #[serde(default)]
    pub ctrl: bool,
    /// Alt modifier
    #[serde(default)]
    pub alt: bool,
    /// Modifier names as an array, e.g. ["ctrl", "shift"]. Recognized
    /// (case-insensitive): "ctrl"/"control", "shift", "alt"/"option",
    /// "meta"/"cmd"/"super". Equivalent to the flat booleans (OR'd together);
    /// the only way to request the meta modifier. Unknown names are an error.
    #[serde(default)]
    pub modifiers: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct KeyDownParams {
    /// Key name, same names as key_press.
    pub key: String,
    /// Shift modifier
    #[serde(default)]
    pub shift: bool,
    /// Ctrl modifier
    #[serde(default)]
    pub ctrl: bool,
    /// Alt modifier
    #[serde(default)]
    pub alt: bool,
    /// Modifier names as an array. Same names as key_press.
    #[serde(default)]
    pub modifiers: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct KeyUpParams {
    /// Key name, same names as key_press. Must match the key_down this
    /// releases so the press and release pair up.
    pub key: String,
    /// Shift modifier
    #[serde(default)]
    pub shift: bool,
    /// Ctrl modifier
    #[serde(default)]
    pub ctrl: bool,
    /// Alt modifier
    #[serde(default)]
    pub alt: bool,
    /// Modifier names as an array. Same names as key_press.
    #[serde(default)]
    pub modifiers: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LaunchAppParams {
    /// Cargo package name to run (e.g. "hello-rinch-dom" or "ui-zoo-desktop")
    pub package: String,
    /// Additional cargo arguments (e.g. "--features debug")
    #[serde(default)]
    pub extra_args: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CaretPositionParams {
    /// The DOM node ID
    pub node_id: u64,
    /// Byte offset in the node's text content
    pub byte_offset: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GlyphBoundsParams {
    /// The DOM node ID
    pub node_id: u64,
    /// Byte offset in the node's text content
    pub byte_offset: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PerfStatsParams {
    /// Zero every counter after reading them, so the next call reports only
    /// what happened in between.
    #[serde(default)]
    pub reset: bool,
}

/// The tool error for the first name in a `modifiers` array the runtime does
/// not know, so an unknown name is rejected before anything reaches the app.
/// The names are those of `rinch_debug::fold_modifier_names`, which the app
/// applies.
pub(super) fn unknown_modifier_error(names: &[String]) -> Option<CallToolResult> {
    let name = names.iter().find(|name| {
        !matches!(
            name.to_ascii_lowercase().as_str(),
            "ctrl" | "control" | "shift" | "alt" | "option" | "meta" | "cmd" | "super"
        )
    })?;
    Some(CallToolResult::error(vec![Content::text(format!(
        "Unknown modifier name: {name:?} (expected ctrl/control, shift, alt/option, meta/cmd/super)"
    ))]))
}

#[cfg(test)]
mod key_press_params_tests;
#[cfg(test)]
mod pointer_modifiers_params_tests;
