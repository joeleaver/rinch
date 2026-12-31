//! Transparent wrappers that suit the namespace they land in (#3274).
//!
//! `rsx!` needs a container wherever a piece of markup has to be **one** node
//! but holds several: a branch of an `if`/`match` or a `for` row with more than
//! one child, an `else if`, control flow at the root of an `rsx!`, a
//! `Vec<NodeHandle>` in a position with no parent element. In HTML that
//! container is `<div style="display:contents">`, which lays out as if it were
//! not there. **Inside an `<svg>` a `<div>` is not SVG content**: the browser
//! does not render it and `rinch-dom`'s SVG painter does not descend into it,
//! so everything inside vanished. There the container is an SVG `<g>`, which
//! groups and paints its children and, with no attributes, changes nothing
//! else.
//!
//! Which one to make is decided by where the wrapper will be inserted:
//!
//! - the innermost **destination** the `rsx!` codegen declared for this scope
//!   with [`build_into`] — an element child that is a component or an
//!   expression is built while its parent element is known, but through the
//!   same scope as that element, whose own parent says nothing about it;
//! - otherwise the scope's [`parent`](RenderScope::parent): the `if`/`for`/
//!   `match` runtime builds each branch and row in a child scope whose parent
//!   is the element the markers sit in.
//!
//! That node is SVG content by [`is_svg_content`].

use std::cell::RefCell;
use std::marker::PhantomData;

use super::{NodeHandle, RenderScope, ScopeId, is_svg_content_tag};

thread_local! {
    /// The destinations [`build_into`] declared, innermost last.
    static DESTINATIONS: RefCell<Vec<(ScopeId, NodeHandle)>> = const { RefCell::new(Vec::new()) };
}

/// Declares, while it lives, that what `scope` builds is going into `parent`.
/// Returned by [`build_into`]; dropping it ends the declaration.
#[must_use = "the destination is declared only while the guard lives"]
pub struct DestinationGuard {
    /// The stack's length before this guard's entry: dropping truncates back
    /// to it, so a guard dropped out of order (or one inside it forgotten)
    /// cannot leave an entry behind or pop someone else's.
    depth: usize,
    /// The stack is thread-local, so the guard must be dropped on the thread
    /// that made it.
    _not_send: PhantomData<*const ()>,
}

impl Drop for DestinationGuard {
    fn drop(&mut self) {
        DESTINATIONS.with(|d| d.borrow_mut().truncate(self.depth));
    }
}

/// After a cut on the web ([`crate::leftovers`]): nothing is being built.
pub(super) fn reset_leftovers() {
    DESTINATIONS.with(|d| d.borrow_mut().clear());
}

/// Declare that what `scope` builds until the guard drops is inserted into
/// `parent`, so a transparent wrapper made through `scope` meanwhile suits
/// `parent`'s namespace. `rsx!` emits this around an element child that is a
/// component or an expression; app code rarely needs it.
pub fn build_into(scope: &RenderScope, parent: &NodeHandle) -> DestinationGuard {
    let depth = DESTINATIONS.with(|d| {
        let mut d = d.borrow_mut();
        d.push((scope.id(), parent.clone()));
        d.len() - 1
    });
    DestinationGuard {
        depth,
        _not_send: PhantomData,
    }
}

/// Where a wrapper made through `scope` now will be inserted: the innermost
/// destination declared for this scope, else the scope's parent.
fn destination(scope: &RenderScope) -> NodeHandle {
    let id = scope.id();
    DESTINATIONS
        .with(|d| {
            d.borrow()
                .iter()
                .rev()
                .find(|(s, _)| *s == id)
                .map(|(_, node)| node.clone())
        })
        .unwrap_or_else(|| scope.parent())
}

/// Whether children inserted into `node` are **SVG content**: the nearest
/// element that settles it, from `node` up, is an SVG element other than
/// `<foreignObject>` (whose children are HTML again).
///
/// `a`, `script`, `style` and `title` name both an HTML and an SVG element, so
/// they settle nothing and their parent is asked. A detached node with no
/// settling ancestor, a text node and the document answer `false`.
pub fn is_svg_content(node: &NodeHandle) -> bool {
    let mut current = Some(node.clone());
    while let Some(n) = current {
        match n.tag_name().as_deref() {
            Some("foreignObject") => return false,
            Some(tag) if is_svg_content_tag(tag) => return true,
            Some("a" | "script" | "style" | "title") => {}
            _ => return false,
        }
        current = n.parent_node();
    }
    false
}

/// A transparent wrapper for content `scope` is building: an SVG `<g>` where
/// it will land in SVG content, else `<div style="display:contents">`.
pub fn create_contents_wrapper(scope: &mut RenderScope) -> NodeHandle {
    if is_svg_content(&destination(scope)) {
        scope.create_element("g")
    } else {
        let div = scope.create_element("div");
        div.set_attribute("style", "display:contents");
        div
    }
}

#[cfg(test)]
#[path = "contents_wrapper_tests.rs"]
mod tests;
