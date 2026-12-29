//! Which element a click is for, when it runs at the release.
//!
//! A `data-rid` runs on the press, except where the press may still become
//! something else: a press on a link in selectable text (`HeldLinkClick`) and
//! one on a draggable (`PendingDrag`). Those two click at the release, and ask
//! [`RinchApp::release_click_target`] for the element, by Chrome 158's rule
//! (measured with real input, mouse, pen and touch):
//!
//! - **Mouse and pen**: the nearest common ancestor of the element pressed and
//!   the one released on, and no click at all once the pressed element left
//!   the document, or was moved in it, between the two
//!   (`Interaction::press_target`). The pressed *element*: a new text in it is
//!   still a click on it, a new element in its place is not.
//! - **Touch**: the element under the finger as it lifts, whatever was there
//!   when it landed, and nothing once it lifts further than
//!   [`TOUCH_CLICK_SLOP`] away.
//!
//! The walk from that element to a handler is the press's own
//! ([`click_claim`]), so a disabled control stops it wherever it starts.
//!
//! **A release only clicks.** What belongs to a press starts from a press:
//! [`click_claim`] answers `DragWindow` for [`ClickAt::Press`] alone, and the
//! work a press on a draggable put off (a field's or a surface's focus, a
//! `<select>`'s list, a text selection) runs at the release only on the
//! element that was pressed ([`RinchApp::press_work_stands`]), never on one
//! that has come under the point since. Otherwise the release moves no focus
//! at all: it neither focuses that one nor blurs what has the keyboard, which
//! may be a field the app put there and focused during the press.

use super::*;
use crate::render_surface::SurfacePointerKind;

/// How far, in logical pixels, a finger may lift from where it landed and
/// still click: Chrome's touch slop.
const TOUCH_CLICK_SLOP: f32 = 15.0;

/// What a click on an element does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClickClaim {
    /// Runs the `data-rid` handler of a node.
    Rid {
        node: u64,
        handler: usize,
        /// The node is a `BACKDROP_ATTRIBUTE` backdrop.
        backdrop: bool,
    },
    /// Moves the window (`data-drag-window`). Only ever a press's.
    DragWindow,
}

/// Where a click starts its walk to a handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClickAt {
    /// The node under the press: the click runs on the press.
    Press,
    /// The element [`RinchApp::release_click_target`] answered: the click
    /// runs at the release, and `None` is no click.
    Release(Option<u64>),
}

/// The click a click on `start` makes: the nearest live `data-rid` or, for a
/// press, `data-drag-window` from it up, and the nearest `<a href>` on the way there
/// (`events::click_link`). An IFC's text is hit as its root, so `start` is
/// the text node or inline element under the point (`shared_event_target`):
/// an inline `<a>` or `onclick` span in a paragraph is on the way, as in a
/// browser.
///
/// A disabled form control swallows the click: one on it or on anything
/// inside it reaches no handler, below or above it (#3772, Chrome 159). The
/// rule is `rinch_dom::click_is_blocked`, which keyboard activation and the
/// accessibility tree's `Click` ask of their start node too. A
/// `data-drag-window` does not take such a press either: the press was on the
/// control.
///
/// At a release a `data-drag-window` is an element like any other, as it is
/// to a browser's `click`: no button is held to move the window with, and the
/// walk goes on to a handler above it.
///
/// The liveness probe keeps a *stale* `data-rid` from swallowing the click.
/// Disposing a scope frees its handlers (issue #141) but nothing strips the
/// attribute from a node that outlives them, and this walk commits to the
/// first node carrying one, so without the probe a dead button would consume
/// clicks that belong to the row, backdrop or modal wrapping it, silently and
/// permanently.
pub(super) fn click_claim(
    tree: &rinch_dom::NodeTree,
    start: u64,
    at: ClickAt,
) -> (Option<ClickClaim>, Option<String>) {
    let mut link: Option<String> = None;
    if rinch_dom::click_is_blocked(tree, start) {
        return (None, link);
    }
    let mut cur = Some(start);
    while let Some(id) = cur {
        let Some(node) = tree.get(id) else {
            break;
        };
        if link.is_none()
            && node.tag() == Some("a")
            && let Some(href) = node.attributes().get("href")
        {
            link = Some(href.to_string());
        }
        if let Some(events::EventHandlerId(handler)) = rinch_dom::live_click_handler(node) {
            let backdrop = node
                .attributes()
                .get(events::BACKDROP_ATTRIBUTE)
                .is_some_and(rinch_core::dom::data_attr_is_on);
            let claim = ClickClaim::Rid {
                node: id,
                handler,
                backdrop,
            };
            return (Some(claim), link);
        }
        if at == ClickAt::Press && node.attributes().contains_key("data-drag-window") {
            return (Some(ClickClaim::DragWindow), link);
        }
        cur = node.parent;
    }
    (None, link)
}

impl RinchApp {
    /// Note the element a left press at `(x, y)` lands on, before any of the
    /// press's handlers run: one that removes it removes the click with it.
    pub(super) fn arm_press_target(&mut self, x: f32, y: f32) {
        let Some(doc) = &self.doc else {
            return;
        };
        let target = self.press_element(&doc.borrow(), x, y);
        doc.borrow_mut().tree.interaction.press_target = target;
    }

    /// The element a press at `(x, y)` is on. A box the page did not write
    /// (`::before`, a list marker, an anonymous block) is minted again by a
    /// restyle or a layout, so a press on one is on its element, as in the
    /// DOM.
    fn press_element(&self, d: &RinchDocument, x: f32, y: f32) -> Option<u64> {
        let mut target = self.shared_target(d, x, y);
        while let Some(node) = target.and_then(|id| d.tree.get(id))
            && (node.is_pseudo_element || node.is_anonymous_block_box)
        {
            target = node.parent;
        }
        target
    }

    /// Whether the work of the press at `(x, y)` (moving or dropping the
    /// focus, a `<select>`'s list, a text selection) may run. Always, on the press. At the release, where
    /// a press on a draggable puts it off to, only while the element pressed
    /// is still the one at that point: what replaced it, or moved there, was
    /// never pressed. A finger's press is at its release in Chrome, on
    /// whatever is there by then.
    pub(super) fn press_work_stands(&self, at: ClickAt, (x, y): (f32, f32)) -> bool {
        if at == ClickAt::Press
            || crate::render_surface::current_pointer(false).kind == SurfacePointerKind::Touch
        {
            return true;
        }
        let Some(doc) = &self.doc else {
            return false;
        };
        let d = doc.borrow();
        let pressed = d.tree.interaction.press_target;
        pressed.is_some() && self.press_element(&d, x, y) == pressed
    }

    /// The element the release at `released`, of the left press made at
    /// `pressed`, clicks; `None` when it is no click (the module docs).
    pub(super) fn release_click_target(
        &self,
        pressed: (f32, f32),
        released: (f32, f32),
    ) -> Option<u64> {
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();
        let under = self.shared_target(&d, released.0, released.1)?;
        if crate::render_surface::current_pointer(false).kind == SurfacePointerKind::Touch {
            let (dx, dy) = (released.0 - pressed.0, released.1 - pressed.1);
            return (dx.hypot(dy) <= TOUCH_CLICK_SLOP).then_some(under);
        }
        dblclick::common_inclusive_ancestor(&d.tree, d.tree.interaction.press_target?, under)
    }

    /// The left press is over: nothing is pressed.
    pub(super) fn forget_press_target(&mut self) {
        if let Some(doc) = &self.doc {
            doc.borrow_mut().tree.interaction.press_target = None;
        }
    }

    /// The release of the press that started a selection: a link click held
    /// for it ([`HeldLinkClick`]) runs now, if nothing was selected, on the
    /// element the release at `released` clicks. Asked of the document as it
    /// is now: a control disabled since the press, say by a field's commit or
    /// a timer, clicks nothing (#3873), and neither does one that was
    /// removed.
    pub(super) fn release_held_link_click(&mut self, released: (f32, f32)) {
        let Some(held) = self.held_link_click.take() else {
            return;
        };
        if self.text_selection.as_ref().is_some_and(|s| !s.is_empty()) {
            return;
        }
        let Some(target) = self.release_click_target(held.at, released) else {
            return;
        };
        let (claim, link) = {
            let Some(doc) = &self.doc else {
                return;
            };
            click_claim(&doc.borrow().tree, target, ClickAt::Release(Some(target)))
        };
        if let Some(ClickClaim::Rid { node, handler, .. }) = claim {
            self.dispatch_rid_click(
                node,
                handler,
                held.text_hit,
                held.at,
                MouseButton::Left,
                held.viewport,
                link,
            );
        }
    }
}
