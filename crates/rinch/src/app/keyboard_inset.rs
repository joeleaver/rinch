//! Keeping the focused field clear of the on-screen keyboard.
//!
//! The keyboard covers the bottom of the window and the layout stays as it
//! is: an app that wants a bar or a list above it pads by
//! [`keyboard_inset`](crate::window::keyboard_inset). The field is rinch's to
//! keep in sight. After a layout in which the keyboard came or grew, another
//! field took the focus or the caret moved, the field (its caret, for one
//! taller than the room left) is scrolled clear by the scrollers it is in,
//! innermost first. A field in sight already moves nothing, and a scroll of
//! the user's asks for nothing, so it is left alone.
//!
//! **Past the end.** Where no scroller has the range, a field at the bottom of
//! a page that fits its window, the page scrolls past its content's end by what
//! is missing (`ScrollState::keyboard_pan`).
//!
//! **Going back.** As the keyboard goes, so does that extra range, and each
//! scroller the keyboard's coming moved is put back, unless it has been
//! scrolled since or the user went on to another field or typed the caret out
//! of view: they are then where they want to be.

use peniko::kurbo::Rect;
use rinch_core::dom::DomLayout;
use rinch_dom::paint::scrollbar::{ScrollbarAxis, scroll_bounds};
use rinch_dom::scroll_snap::rect_in_box;

use super::*;

/// The keyboard over a window, and what was done about it.
#[derive(Default)]
pub(crate) struct Keyboard {
    /// How much of the window's bottom it covers, in CSS pixels.
    inset: f64,
    /// What the last [`RinchApp::follow_keyboard`] acted on; `None` while the
    /// keyboard is down.
    seen: Option<Seen>,
    /// The scrollers its coming moved.
    moved: Vec<Moved>,
    /// Where the boxes around the field were scrolled to when the keyboard
    /// last moved, before the layout the app answered it with: a page that
    /// gives up its bottom padding shrinks a list's range, and the clamp is
    /// the keyboard's doing too.
    before: Vec<(u64, f64)>,
}

#[derive(Clone, Copy)]
struct Moved {
    scroller: u64,
    /// Its vertical offset before the keyboard, and where that left it.
    before: f64,
    after: f64,
}

/// What decides whether the field has to be looked at again.
#[derive(Clone, Copy)]
struct Seen {
    inset: f64,
    viewport: (f32, f32),
    caret: Option<Caret>,
}

/// The focused field's caret, in the border box of `node`: the field, or the
/// text block of an editor. Not where it is in the window, which the user's
/// own scroll moves.
#[derive(Clone, Copy)]
struct Caret {
    node: u64,
    /// The focused element, an editor's container.
    field: u64,
    rect: Rect,
}

impl Seen {
    fn field(&self) -> Option<u64> {
        self.caret.map(|c| c.field)
    }

    /// Whether `other` asks for nothing new. The caret comes from window
    /// coordinates, so a scroll shifts it by a rounding error.
    fn same(&self, other: &Seen) -> bool {
        let caret = match (self.caret, other.caret) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                let near = |a: f64, b: f64| (a - b).abs() < 1.0;
                a.node == b.node
                    && a.field == b.field
                    && near(a.rect.x0, b.rect.x0)
                    && near(a.rect.y0, b.rect.y0)
                    && near(a.rect.y1, b.rect.y1)
            }
            _ => false,
        };
        caret && self.inset == other.inset && self.viewport == other.viewport
    }
}

impl RinchApp {
    /// The on-screen keyboard covers `inset` CSS pixels of the window's bottom
    /// edge, none of it with `0`. Published as
    /// [`keyboard_inset`](crate::window::keyboard_inset); the next layout
    /// brings the focused field clear. Returns whether that is a change.
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn set_keyboard_inset(&mut self, inset: f64) -> bool {
        let inset = inset.max(0.0);
        if inset == self.keyboard.inset {
            return false;
        }
        self.keyboard.inset = inset;
        let field = self.caret_in_field().map(|c| c.node);
        if let Some(doc) = &self.doc {
            let d = doc.borrow();
            // Judged before the layout the app answers with, whose clamps are
            // not the user's scrolls.
            self.keyboard.moved.retain(|m| {
                let at = d.tree.get(m.scroller).map(|n| n.scroll_offset.1);
                at == Some(m.after)
            });
            self.keyboard.before = field.map_or(Vec::new(), |f| offsets_around(&d, f));
        }
        self.publish_window_state(crate::window::WindowFacts {
            keyboard: Some(inset),
            ..Default::default()
        });
        true
    }

    /// Whether the field with the focus has left the document, as the field of
    /// a rename does when Return ends it. The focus stays on it until something
    /// else takes it.
    #[cfg(all(feature = "windowing", any(target_os = "ios", test)))]
    pub(crate) fn typing_field_is_gone(&self) -> bool {
        let (FocusTarget::Input(node) | FocusTarget::Editor(node)) = self.focus_target else {
            return false;
        };
        let Some(doc) = &self.doc else { return false };
        !doc.borrow().is_in_document(node)
    }

    /// What [`Self::set_keyboard_inset`] last said.
    #[cfg(feature = "windowing")]
    pub(crate) fn keyboard_inset(&self) -> f64 {
        self.keyboard.inset
    }

    /// Whether [`Self::follow_keyboard`] has something to do, which a layout
    /// has to run for.
    pub(super) fn keyboard_follow_owed(&self) -> bool {
        match (self.keyboard.inset > 0.0, &self.keyboard.seen) {
            (false, None) => false,
            (false, Some(_)) | (true, None) => true,
            (true, Some(seen)) => !seen.same(&self.keyboard_now()),
        }
    }

    fn keyboard_now(&self) -> Seen {
        let viewport = self.doc.as_ref().and_then(|d| d.borrow().viewport_size());
        Seen {
            inset: self.keyboard.inset,
            viewport: viewport.unwrap_or_default(),
            caret: self.caret_in_field(),
        }
    }

    /// The caret of the field the keyboard types into.
    fn caret_in_field(&self) -> Option<Caret> {
        let ime = self.ime_state();
        let area = ime.cursor_area.filter(|_| ime.enabled)?;
        let (field, node) = match self.focus_target {
            FocusTarget::Input(n) | FocusTarget::Node(n) => (n, n),
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(container) => {
                let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
                let (block, _) = handle.caret_address(handle.selection().head())?;
                (container, block)
            }
            _ => return None,
        };
        let (x, y) = (f64::from(area.x), f64::from(area.y));
        let window = Rect::new(x, y, x + f64::from(area.width), y + f64::from(area.height));
        let d = self.doc.as_ref()?.borrow();
        let own = d.tree.get(node)?.layout;
        // A caret scrolled out of its own field is at the edge it left by.
        let (w, h) = (f64::from(own.width), f64::from(own.height));
        let r = rect_in_box(&d.tree, node, window)?;
        let rect = Rect::new(
            r.x0.clamp(0.0, w),
            r.y0.clamp(0.0, h),
            r.x1.clamp(0.0, w),
            r.y1.clamp(0.0, h),
        );
        Some(Caret { node, field, rect })
    }

    /// After a layout: bring the focused field clear of the keyboard if
    /// something about either changed, or put the page back when the keyboard
    /// has gone.
    pub(super) fn follow_keyboard(&mut self) {
        if !self.keyboard_follow_owed() {
            return;
        }
        let Some(doc) = self.doc.clone() else { return };
        let mut d = doc.borrow_mut();
        d.tree.scroll.keyboard_inset = self.keyboard.inset;
        if self.keyboard.inset <= 0.0 {
            d.tree.scroll.keyboard_pan = 0.0;
            self.keyboard.before.clear();
            for m in std::mem::take(&mut self.keyboard.moved) {
                self.scene_dirty |= scroll_to(&mut d, m.scroller, m.before);
            }
            // What was scrolled since comes back into the page's own range.
            let body = d.tree.body_id;
            if let Some(at) = d.tree.get(body).map(|n| n.scroll_offset.1) {
                self.scene_dirty |= scroll_to(&mut d, body, at);
            }
            self.keyboard.seen = None;
            return;
        }
        drop(d);
        let now = self.keyboard_now();
        let before = self.keyboard.seen.replace(now);
        let was = std::mem::take(&mut self.keyboard.before);
        let Some(caret) = now.caret else { return };
        let mut d = doc.borrow_mut();
        let was = if was.is_empty() {
            offsets_around(&d, caret.node)
        } else {
            was
        };
        let (node, part) = part_to_show(&d, &caret, now.inset);
        // All the range there could be, then only what was used.
        d.tree.scroll.keyboard_pan = now.inset;
        let changed = scroll_into_view::reveal_above_keyboard(&mut d, node, part);
        d.tree.scroll.keyboard_pan = 0.0;
        let body = d.tree.body_id;
        let end = scroll_bounds(&d.tree, body, ScrollbarAxis::Vertical).1;
        let at = d.tree.get(body).map_or(0.0, |n| n.scroll_offset.1);
        d.tree.scroll.keyboard_pan = (at - end).clamp(0.0, now.inset);
        self.scene_dirty |= changed;

        let keyboard_moved =
            before.is_none_or(|b| b.inset != now.inset || b.viewport != now.viewport);
        if !keyboard_moved && before.and_then(|b| b.field()) != now.field() {
            // On to another field: the page is where the user took it.
            self.keyboard.moved.clear();
        }
        for (scroller, before) in was {
            let after = d.tree.get(scroller).map_or(before, |n| n.scroll_offset.1);
            if after == before {
                continue;
            }
            let known = self
                .keyboard
                .moved
                .iter()
                .position(|m| m.scroller == scroller);
            match (known, keyboard_moved) {
                (Some(i), true) => self.keyboard.moved[i].after = after,
                (None, true) => self.keyboard.moved.push(Moved {
                    scroller,
                    before,
                    after,
                }),
                (Some(i), false) => drop(self.keyboard.moved.swap_remove(i)),
                (None, false) => {}
            }
        }
    }
}

/// The vertical offset of every box around `node`.
fn offsets_around(d: &RinchDocument, node: u64) -> Vec<(u64, f64)> {
    let parent = |n: u64| d.tree.get(n).and_then(|n| n.parent);
    std::iter::successors(parent(node), |&n| parent(n))
        .filter_map(|n| Some((n, d.tree.get(n)?.scroll_offset.1)))
        .collect()
}

/// What of the field to show, as a node and a rectangle in its border box: all
/// of it where the room above the keyboard holds it, else its caret.
fn part_to_show(d: &RinchDocument, caret: &Caret, inset: f64) -> (u64, Rect) {
    let whole = || {
        let layout = d.tree.get(caret.field)?.layout;
        let (w, h) = (f64::from(layout.width), f64::from(layout.height));
        let mut room = f64::from(d.viewport_size()?.1) - inset;
        // The scrollers it is in may be lower than that.
        let mut at = d.tree.get(caret.field)?.parent;
        while let Some(n) = at.and_then(|n| d.tree.get(n)) {
            if n.scrolls_y() {
                room = room.min(f64::from(n.layout.height));
            }
            at = n.parent;
        }
        let fits = h + 2.0 * scroll_into_view::KEYBOARD_GAP <= room;
        fits.then(|| (caret.field, Rect::new(0.0, 0.0, w, h)))
    };
    whole().unwrap_or((caret.node, caret.rect))
}

/// Scroll `scroller` to `y`, held to its range. Returns whether it moved.
fn scroll_to(d: &mut RinchDocument, scroller: u64, y: f64) -> bool {
    let (min, max) = scroll_bounds(&d.tree, scroller, ScrollbarAxis::Vertical);
    let y = d.tree.snap_scroll_offset(y.clamp(min, max));
    let Some(node) = d.tree.nodes.get_mut(scroller) else {
        return false;
    };
    if node.scroll_offset.1 == y {
        return false;
    }
    node.scroll_offset.1 = y;
    d.tree.mark_scrolled(scroller);
    d.tree.queue_scroll_event(scroller);
    true
}
