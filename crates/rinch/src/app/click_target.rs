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
//! ([`click_claim`]), so a disabled control stops it on the way up, wherever it starts.
//!
//! **The press settles the focus, once; a release only clicks.** That is
//! Chrome's order (159, measured with real input). A mouse's or a pen's press
//! on a draggable moves the focus at once, as any other press does
//! ([`ClickAt::HeldPress`]): a field, surface, `<select>` or focusable element
//! under it takes the keyboard, and otherwise what had it is blurred, its
//! `onchange` run, unless `data-nofocus` (or, for an editor, a `data-rid`)
//! keeps it. The release then moves no focus, so it does not matter to the
//! focus what became of the pressed element, whether a drag started or the
//! press was cancelled, and what the app focused during the press stays
//! focused.
//!
//! A finger may still pan or drag, and Chrome sends its whole press as it
//! lifts, if it was a tap. So a finger on a draggable moves no focus when it
//! lands, and as it lifts settles it by the same code, on what is under it
//! then (`PendingDrag::focus_waits`). A drag or a cancel moves none.
//!
//! The rest of what belongs to a press starts from a press too:
//! [`click_claim`] answers `DragWindow` for [`ClickAt::Press`] alone. What a
//! press on a draggable must still put off, as it may become a drag (a
//! surface's press, a `<select>`'s list, a text selection), runs at the
//! release only on the element that was pressed
//! ([`RinchApp::press_work_stands`]), never on one that has come under the
//! point since.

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

/// Which part of a press and its click [`RinchApp::handle_click`] is to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClickAt {
    /// All of it: the click runs on the press, on the node under it.
    Press,
    /// The focus alone: a mouse's or a pen's press on a draggable, whose rest
    /// waits for the release.
    HeldPress,
    /// The release of a press on a draggable.
    Release {
        /// The element [`RinchApp::release_click_target`] answered; `None` is
        /// no click.
        target: Option<u64>,
        /// A finger's, whose press settled no focus.
        settles_focus: bool,
    },
}

impl ClickAt {
    /// Whether this is where the press settles the focus (the module docs).
    pub(super) fn settles_focus(self) -> bool {
        match self {
            ClickAt::Press | ClickAt::HeldPress => true,
            ClickAt::Release { settles_focus, .. } => settles_focus,
        }
    }
}

/// The click a click on `start` makes: the nearest live `data-rid` or, for a
/// press, `data-drag-window` from it up, and the nearest `<a href>` on the way
/// there (`events::click_link`). An IFC's text is hit as its root, so `start` is
/// the text node or inline element under the point (`shared_event_target`):
/// an inline `<a>` or `onclick` span in a paragraph is on the way, as in a
/// browser.
///
/// A disabled form control stops the click (#3772, #3945, Chrome 159): it
/// reaches the handlers inside the control, and neither the control's own nor
/// one above it. The rule is `rinch_dom::click_handler_from`'s, which keyboard
/// activation and the accessibility tree's `Click` follow too. A
/// `data-drag-window` above the control does not take such a press either:
/// the press was on the control.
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
    let mut cur = Some(start);
    while let Some(id) = cur {
        let Some(node) = tree.get(id) else {
            break;
        };
        if rinch_dom::node_blocks_click(tree, id) {
            break;
        }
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
    /// A press on a scrollbar is on `bar`, its scroller.
    pub(super) fn arm_press_target(&mut self, x: f32, y: f32, bar: Option<u64>) {
        let Some(doc) = &self.doc else {
            return;
        };
        let target = bar.or_else(|| self.press_element(&doc.borrow(), x, y));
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

    /// Whether the work of the press at `(x, y)` other than its focus (a
    /// surface's press, a `<select>`'s list, a text selection) may run now. At
    /// the release a press on a draggable puts it off to, only while the
    /// element pressed is still the one at that point: what replaced it, or
    /// moved there, was never pressed. A finger's press is at its release in
    /// Chrome, on whatever is there by then.
    pub(super) fn press_work_stands(&self, at: ClickAt, (x, y): (f32, f32)) -> bool {
        match at {
            ClickAt::HeldPress => return false,
            ClickAt::Release {
                settles_focus: false,
                ..
            } => {}
            _ => return true,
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

    /// Whether the element of the left press being handled was taken out of its
    /// place by a handler of that press.
    pub(super) fn press_target_is_gone(&self) -> bool {
        self.doc.is_some() && self.press_target().is_none()
    }

    /// Whether the press's own `onmousedown` left something else at `(x, y)`,
    /// where `pressed` was. An element only moved is still there: the page is
    /// not laid out again yet.
    pub(super) fn press_was_rebuilt(&self, pressed: Option<u64>, (x, y): (f32, f32)) -> bool {
        pressed.is_some()
            && self.press_target_is_gone()
            && self
                .doc
                .as_ref()
                .is_some_and(|d| self.press_element(&d.borrow(), x, y) != pressed)
    }

    /// The element of the left press in progress, unless it was taken out of
    /// its place since.
    pub(super) fn press_target(&self) -> Option<u64> {
        self.doc.as_ref()?.borrow().tree.interaction.press_target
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
    /// a timer, is not clicked, nor what is around it (#3873), and neither does one that was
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
            let at = ClickAt::Release {
                target: Some(target),
                settles_focus: false,
            };
            click_claim(&doc.borrow().tree, target, at)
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
