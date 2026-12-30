//! Mark component.
//!
//! Highlighted/marked text.

use rinch_core::Component;
use rinch_core::dom::{NodeHandle, RenderScope};

/// Marked/highlighted text component.
///
/// # Example
///
/// ```ignore
/// rsx! {
///     p {
///         "This is " Mark { "important" } " text."
///     }
///     Mark { color: "yellow", "highlighted" }
/// }
/// ```
#[derive(Debug, Default)]
pub struct Mark {
    /// Background color: a raw CSS colour, or a theme colour name or
    /// `"primary"` (its shade 2 in the light scheme, a 25% tint in the dark).
    pub color: String,
}

impl Component for Mark {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let container = rinch_macros::rsx! { mark { class: "rinch-mark" } };

        if !self.color.is_empty() {
            let c = &self.color;
            let style = format!("--rinch-mark-color: {}", crate::color_utils::mark_value(c));
            container.set_attribute("style", &style);
        }

        for child in children {
            container.append_child(child);
        }
        container
    }
}
