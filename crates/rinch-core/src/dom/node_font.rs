//! The stack a node's text is drawn in (#3148), and its direction (#3666).

use super::NodeHandle;

impl NodeHandle {
    /// This element's computed `font-family`, as a CSS list: the stack its
    /// text is drawn in, the theme's `--rinch-font-family` as it resolved
    /// there, or whatever the app's CSS gave the element
    /// ([`DomLayout::computed_font_family`](super::traits::DomLayout::computed_font_family)).
    /// A text node answers its parent's.
    ///
    /// The stack to pass to `rinch::font::inkless_chars` for the text a field
    /// shows: read it from the field (a `TextInput`'s `<input>`), and the
    /// answer is about the faces that field draws with.
    ///
    /// On desktop, as of the **last style pass**, as
    /// [`bounding_rect`](Self::bounding_rect) is of the last layout: `None`
    /// before the element was first styled, and a style written in the same
    /// handler may show only from the next frame on. On the web, the element's
    /// `getComputedStyle`. `None` for a node that is gone, or a host that
    /// cannot read computed styles. Any effects queued run first, as for every
    /// `NodeHandle` operation.
    pub fn computed_font_family(&self) -> Option<String> {
        let doc = self.accessed_doc()?;
        doc.borrow().computed_font_family(self.node_id.0)
    }

    /// Whether this element's computed `direction` is `rtl`
    /// ([`DomLayout::computed_rtl`](super::traits::DomLayout::computed_rtl)):
    /// from a `dir` attribute on it or an ancestor, or the `direction`
    /// property. A text node answers its parent's.
    ///
    /// As [`computed_font_family`](Self::computed_font_family) is: on desktop,
    /// as of the **last style pass** (`None` before the element was first
    /// styled); on the web, the element's `getComputedStyle` (`None` while it
    /// is not in the document). `None` for a node that is gone, or a host
    /// that cannot read computed styles.
    pub fn computed_rtl(&self) -> Option<bool> {
        let doc = self.accessed_doc()?;
        doc.borrow().computed_rtl(self.node_id.0)
    }
}
