//! A node's computed direction (#3666).

use super::NodeHandle;

impl NodeHandle {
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
