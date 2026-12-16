//! `visibility`, `cursor`, `pointer-events` and `user-select`: whether a
//! box is shown, and how it answers the pointer and selection.

use serde::Serialize;

/// CSS visibility property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum VisibilityValue {
    #[default]
    Visible,
    Hidden,
    Collapse,
}

/// CSS cursor property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum CursorValue {
    #[default]
    Auto,
    Default,
    Pointer,
    Text,
    Move,
    NotAllowed,
    Crosshair,
    Grab,
    Grabbing,
    ColResize,
    RowResize,
    NResize,
    SResize,
    EResize,
    WResize,
    NeResize,
    NwResize,
    SeResize,
    SwResize,
    EwResize,
    NsResize,
    Wait,
    Progress,
    Help,
    ZoomIn,
    ZoomOut,
    None,
}

/// CSS pointer-events property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum PointerEventsValue {
    #[default]
    Auto,
    None,
}

/// CSS `user-select` property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum UserSelectValue {
    #[default]
    Auto,
    Text,
    None,
    All,
    Contain,
}

impl UserSelectValue {
    /// Parse from CSS string value.
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "text" => Self::Text,
            "none" => Self::None,
            "all" => Self::All,
            "contain" => Self::Contain,
            _ => Self::Auto,
        }
    }

    /// Whether text is selectable (resolves `auto` as `none` —
    /// UA stylesheet sets `text` on code/pre explicitly).
    pub fn is_selectable(&self) -> bool {
        matches!(self, Self::Text | Self::All | Self::Contain)
    }
}
