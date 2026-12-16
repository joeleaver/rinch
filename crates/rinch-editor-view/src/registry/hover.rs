//! Per-document pointer state: the drag-select anchor and the link and image
//! under the pointer.

use std::cell::Cell;

use super::{DRAG, IMAGE_HOVER, IMAGE_HOVER_LISTENERS, LINK_HOVER, LINK_HOVER_LISTENERS, same_doc};
use crate::handle::EditorHandle;
use crate::images::ImageHover;
use crate::links::LinkHover;
#[cfg(doc)]
use crate::links::LinkSpan;

/// Begin a pointer drag-select at `anchor` (a `Pos.0`) in editor `container` of
/// the document `doc` (`None` for a runtime with a single page-wide pointer
/// stream — see [`drag_anchor`]).
///
/// Replaces `doc`'s own in-progress drag-select, and only that one: a second
/// document's anchor is left in place, because the gesture it belongs to is
/// still being made.
pub fn begin_drag(doc: Option<u64>, container: u64, anchor: usize) {
    DRAG.with_mut(|drags| {
        drags.retain(|(owner, _, _)| !same_doc(*owner, doc));
        drags.push((doc, container, anchor));
    });
}

/// The active drag-select `(container id, anchor position)` for the document
/// `doc`, if one is in progress there.
///
/// Answers `None` for a drag-select armed by a *different* document, so a second
/// `RinchApp` on the same thread (a DevTools window, a second embedded context)
/// neither extends nor reads the first one's selection.
pub fn drag_anchor(doc: Option<u64>) -> Option<(u64, usize)> {
    DRAG.with(|d| {
        d.iter()
            .find(|(owner, _, _)| same_doc(*owner, doc))
            .map(|(_, container, anchor)| (*container, *anchor))
    })
}

/// End any in-progress pointer drag-select **owned by `doc`**. Another
/// document's drag-select is left alone: its mouseup has not happened yet.
pub fn end_drag(doc: Option<u64>) {
    DRAG.with_mut(|d| d.retain(|(owner, _, _)| !same_doc(*owner, doc)));
}

/// Whether any editor on this thread has an [`EditorHandle::on_link_hover`]
/// callback. A runtime asks this on every pointer move before doing any link
/// hover work, so an app that registers none pays one thread-local read per
/// move and no hit test or text query.
pub fn link_hover_wanted() -> bool {
    LINK_HOVER_LISTENERS.with(Cell::get) > 0
}

pub(crate) fn link_hover_listener_added() {
    LINK_HOVER_LISTENERS.with(|c| c.set(c.get() + 1));
}

pub(crate) fn link_hover_listener_removed() {
    // `try_with`: an editor can be dropped during thread-local teardown.
    let _ = LINK_HOVER_LISTENERS.try_with(|c| c.set(c.get().saturating_sub(1)));
}

/// Report which link the pointer of document `doc` is over after a pointer
/// move: `Some((editor, hover))`, or `None` when it is over no link (plain
/// text, outside every editor). `doc` is keyed as [`begin_drag`]'s is (`None`
/// for a runtime with a single page-wide pointer stream).
///
/// Fires the editors' [`EditorHandle::on_link_hover`] callbacks only for a
/// change: a move that stays on the same link of the same editor fires
/// nothing; one that leaves an editor's links fires that editor's `None`; one
/// that reaches a link fires its editor's `Some`, and a move from one link
/// straight onto another link of the same editor fires only the new `Some`.
/// "The same link" is the same [`LinkSpan`] (href, title and range), so a
/// resting pointer whose link was edited is reported again on its next move.
/// Callbacks run after the registry's borrow is released.
pub fn set_link_hover(doc: Option<u64>, hovered: Option<(EditorHandle, LinkHover)>) {
    let previous = LINK_HOVER.with_mut(|h| {
        let index = h.iter().position(|(owner, _, _)| *owner == doc);
        if let (Some(i), Some((editor, hover))) = (index, &hovered)
            && h[i].1.same_editor(editor)
            && h[i].2 == hover.link
        {
            return Err(()); // unchanged
        }
        let previous = index.map(|i| h.remove(i));
        if let Some((editor, hover)) = &hovered {
            h.push((doc, editor.clone(), hover.link.clone()));
        }
        Ok(previous)
    });
    let Ok(previous) = previous else { return };
    if let Some((_, old, _)) = previous
        && hovered
            .as_ref()
            .is_none_or(|(editor, _)| !editor.same_editor(&old))
    {
        old.notify_link_hover(None);
    }
    if let Some((editor, hover)) = &hovered {
        editor.notify_link_hover(Some(hover));
    }
}

/// Whether any editor on this thread has an [`EditorHandle::on_image_hover`]
/// callback: [`link_hover_wanted`]'s question for images, asked on every
/// pointer move before any image hover work.
pub fn image_hover_wanted() -> bool {
    IMAGE_HOVER_LISTENERS.with(Cell::get) > 0
}

pub(crate) fn image_hover_listener_added() {
    IMAGE_HOVER_LISTENERS.with(|c| c.set(c.get() + 1));
}

pub(crate) fn image_hover_listener_removed() {
    // `try_with`: an editor can be dropped during thread-local teardown.
    let _ = IMAGE_HOVER_LISTENERS.try_with(|c| c.set(c.get().saturating_sub(1)));
}

/// Report which image the pointer of document `doc` is over after a pointer
/// move: `Some((editor, hover))`, or `None` when it is over no image of any
/// editor. `doc` is keyed as [`begin_drag`]'s is.
///
/// Fires the editors' [`EditorHandle::on_image_hover`] callbacks only for a
/// change, as [`set_link_hover`] does: leaving an editor's images fires its
/// `None`; reaching an image fires its editor's `Some`; a move from one image
/// straight onto another of the same editor fires only the new `Some`. "The
/// same image" is an equal [`ImageHover`] — position, attrs **and** rect — so
/// the next move over an image that was edited, or that a scroll or a
/// relayout moved under a resting pointer, reports it again with its new box.
/// Callbacks run after the registry's borrow is released.
pub fn set_image_hover(doc: Option<u64>, hovered: Option<(EditorHandle, ImageHover)>) {
    let previous = IMAGE_HOVER.with_mut(|h| {
        let index = h.iter().position(|(owner, _, _)| *owner == doc);
        if let (Some(i), Some((editor, hover))) = (index, &hovered)
            && h[i].1.same_editor(editor)
            && h[i].2 == *hover
        {
            return Err(()); // unchanged
        }
        let previous = index.map(|i| h.remove(i));
        if let Some((editor, hover)) = &hovered {
            h.push((doc, editor.clone(), hover.clone()));
        }
        Ok(previous)
    });
    let Ok(previous) = previous else { return };
    if let Some((_, old, _)) = previous
        && hovered
            .as_ref()
            .is_none_or(|(editor, _)| !editor.same_editor(&old))
    {
        old.notify_image_hover(None);
    }
    if let Some((editor, hover)) = &hovered {
        editor.notify_image_hover(Some(hover));
    }
}
