//! A node's computed direction (#3666) and flex direction (#3084).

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

    /// This element's computed `flex-direction` (`row`, `column-reverse`, …)
    /// when it is a flex container
    /// ([`DomLayout::computed_flex_direction`](super::traits::DomLayout::computed_flex_direction)).
    /// A `display: contents` element answers for the container that lays its
    /// children out. As of the same pass as [`Self::computed_rtl`]; `None`
    /// where that is, or for an element that is not a flex container.
    pub fn computed_flex_direction(&self) -> Option<String> {
        let doc = self.accessed_doc()?;
        doc.borrow().computed_flex_direction(self.node_id.0)
    }
}

impl NodeHandle {
    /// Reactive [`Self::computed_rtl`] of this element (issue #3735),
    /// refreshed when its [`Self::bounds_signal`]s are: after each layout
    /// pass on desktop (a style change that flips `direction` is one), and in
    /// the browser's bounds refresh on the web (any DOM write, a window
    /// resize, a scroll, an image or font load, the end of a transition or
    /// animation). Not seen on the web, as for the bounds signals: a change
    /// no DOM write or listened event reports, such as a sheet edited through
    /// the CSSOM (`insertRule`, `adoptedStyleSheets`) or a media query on
    /// something other than the viewport's size.
    ///
    /// A bounds signal wakes only when a box moves, and a change of direction
    /// need not move one (a zero-width box, or contents drawn by transforms);
    /// this one wakes when the direction flips, and only then. It starts at
    /// the direction the element has now, or left to right where that is not
    /// known yet (an element not yet styled on desktop, or detached on the
    /// web), and keeps its last value while the direction is unknown. Calls
    /// from the same owner return the same signal, as
    /// [`Self::bounds_signal`]'s do; another owner gets its own, freed with
    /// its scope.
    pub fn computed_rtl_signal(&self) -> crate::reactive::Signal<bool> {
        let now = self.computed_rtl().unwrap_or(false);
        let signal =
            crate::reactive::register_direction_signal(self.doc_key(), self.node_id.0, now);
        // Watched as a bounds signal's node is (the browser refreshes both
        // from one set of observers); asked on every call, as
        // `bounds_signal` asks.
        if let Some(doc) = self.doc.upgrade()
            && let Ok(mut doc) = doc.try_borrow_mut()
        {
            doc.watch_bounds(self.node_id);
        }
        signal
    }
}
