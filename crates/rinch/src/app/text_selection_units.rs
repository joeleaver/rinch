//! The extents a gesture selects whole: a word (double click), a paragraph
//! (triple click) and a `user-select: all` element.

use super::text_selection_order::is_float;
use super::text_selection_roots::{root_len, root_text, selectable_roots};
use super::text_selection_text::RootsCache;
use super::*;
use rinch_dom::computed_style::UserSelectValue;

/// An end after the in-flow boxes at its offset, taking no floats.
pub(super) const AFTER_INLINE: EndSide = EndSide {
    after_inline: true,
    takes_floats: false,
};

/// Where a `user-select: all` element under the point `(x, y)` in `root`
/// starts and ends, `((root, offset), (root, offset))`: it is selected
/// whole. `None` when the point is in no such element.
pub(super) fn all_extent(
    tree: &rinch_dom::NodeTree,
    root: u64,
    x: f32,
    y: f32,
) -> Option<((u64, usize), (u64, usize))> {
    let text = super::hit_testing::text_node_at(tree, root, x, y).unwrap_or(root);
    let mut id = Some(text);
    let mut element = None;
    while let Some(i) = id {
        let n = tree.get(i)?;
        if n.is_element() && n.computed_style.user_select != UserSelectValue::Auto {
            if n.computed_style.user_select == UserSelectValue::All {
                element = Some(i);
            }
            break;
        }
        id = n.parent;
    }
    let element = element?;
    let inside = |mut i: u64| loop {
        if i == element {
            return true;
        }
        match tree.get(i).and_then(|n| n.parent) {
            Some(p) => i = p,
            None => return false,
        }
    };
    if inside(root) {
        // A block: every root in it.
        let roots = selectable_roots(tree, element);
        let (&first, &last) = (roots.first()?, roots.last()?);
        return Some(((first, 0), (last, root_len(tree, last))));
    }
    let layout = tree.get(root)?.text_layout.as_ref()?;
    let mut spans = layout.text_ranges.iter().filter(|r| inside(r.node_id));
    let first = spans.next()?;
    let (lo, hi) = spans.fold((first.flat_start, first.flat_end), |(lo, hi), r| {
        (lo.min(r.flat_start), hi.max(r.flat_end))
    });
    Some(((root, lo), (root, hi)))
}

/// What stands in root `p`'s lines that is not text, in document order:
/// each box element (an atomic inline, a picture, a float or positioned
/// box) and where it stands in `p`'s text.
fn line_boxes(tree: &rinch_dom::NodeTree, p: u64) -> Vec<(u64, usize)> {
    use rinch_dom::computed_style::DisplayValue;
    let Some(n) = tree.get(p) else {
        return Vec::new();
    };
    let mut stack: Vec<u64> = if n.is_anonymous_block_box {
        n.run_members.iter().rev().copied().collect()
    } else {
        n.children.iter().rev().copied().collect()
    };
    let mut out = Vec::new();
    while let Some(id) = stack.pop() {
        let Some(c) = tree.get(id) else {
            continue;
        };
        if c.tag().is_none() || c.computed_style.display == DisplayValue::None {
            continue;
        }
        let in_line = matches!(
            c.computed_style.display,
            DisplayValue::Inline | DisplayValue::Contents
        ) && !matches!(c.tag(), Some("img" | "iframe"))
            && !is_float(c);
        if in_line {
            stack.extend(c.children.iter().rev().copied());
        } else {
            out.push((id, super::text_selection_order::box_offset(tree, p, id)));
        }
    }
    out
}

/// A word double-clicked at `offset` in `root`: its two ends. It runs on
/// through an `inline-block`, `inline-flex` or float touching it with no
/// break between, into that box's text up to a break there; a picture or
/// an inline table ends it (Chrome 158, #2259). A start leaves out the
/// boxes at its offset it did not run through, an end the same.
pub(super) fn word_unit(
    tree: &rinch_dom::NodeTree,
    root: u64,
    offset: usize,
) -> (SelectionEnd, SelectionEnd) {
    let text = root_text(tree, root).unwrap_or_default();
    let (s, e) = super::word_around(&text, offset).unwrap_or((offset, offset));
    let mut start = (root, s, AFTER_INLINE);
    let mut end = (root, e, EndSide::default());
    if s == e {
        return (start, end);
    }
    let boxes = line_boxes(tree, root);
    let takes_all = |after_inline| EndSide {
        after_inline,
        takes_floats: true,
    };
    // The box touching the word at its start: the last of those there.
    if let Some(&(b, _)) = boxes.iter().rfind(|&&(_, at)| at == s)
        && let Some((r, lo, hi)) = word_box_root(tree, b, false)
    {
        let t = root_text(tree, r).unwrap_or_default();
        if let Some((ws, we)) = super::word_around(&t, hi)
            && we == hi
        {
            start = if ws > lo {
                (r, ws, EndSide::default())
            } else {
                (root, s, takes_all(false))
            };
        }
    }
    // And at its end: the first of those there.
    if let Some(&(b, _)) = boxes.iter().find(|&&(_, at)| at == e)
        && let Some((r, lo, hi)) = word_box_root(tree, b, true)
    {
        let t = root_text(tree, r).unwrap_or_default();
        if let Some((ws, we)) = super::word_around(&t, lo)
            && ws == lo
        {
            end = if we < hi {
                (r, we, EndSide::default())
            } else {
                (root, e, takes_all(true))
            };
        }
    }
    (start, end)
}

/// The root inside box `b` a word touching it runs into, with the drawn
/// part of its text: the box's last root (`first`: its first, for a box
/// after the word). `None` for a picture, an inline table, a button after
/// the word, or a box with no text drawn.
fn word_box_root(tree: &rinch_dom::NodeTree, b: u64, first: bool) -> Option<(u64, usize, usize)> {
    let n = tree.get(b)?;
    // A button after a word ends it; one before it does not (Chrome 158:
    // `word<button>OK</button>` selects "word", `<button>OK</button>word`
    // "OKword").
    if matches!(n.tag(), Some("img" | "iframe"))
        || n.computed_style.table_part == rinch_dom::computed_style::TablePart::Table
        || (first && n.tag() == Some("button"))
    {
        return None;
    }
    let roots = selectable_roots(tree, b);
    let r = if first { roots.first() } else { roots.last() }?;
    let (lo, hi) = super::text_selection_text::rendered_span(tree, *r)?;
    Some((*r, lo, hi))
}

/// A paragraph triple-clicked at `offset` in `root`: its two ends, as
/// Chrome 158 has them (#2256). The paragraph is in the outermost root
/// holding `root` (the one an `inline-block` stands in), not above `host`.
/// It starts after a `<br>` or a float before the offset (a float is a
/// block: a paragraph's edge), else at the root's start, and ends after
/// the next `<br>`, at the next float, or else at the start of the next
/// root with text, so its copy ends with its line breaks; the last root
/// of all ends at its own end. The start takes the in-flow boxes there, an
/// end at the root's end or a float those before it.
pub(super) fn paragraph_unit(
    tree: &rinch_dom::NodeTree,
    cache: &RootsCache,
    root: u64,
    offset: usize,
    host: u64,
) -> (SelectionEnd, SelectionEnd) {
    use super::text_selection_order::{box_offset, holds, outermost_root};
    use super::text_selection_text::rendered_span;
    let p = outermost_root(tree, root, host);
    let at = if p == root {
        offset
    } else {
        box_offset(tree, p, root)
    };
    let len = root_len(tree, p);
    let drawn_end = rendered_span(tree, p).map_or(len, |(_, hi)| hi);
    let mut start = 0;
    // The nearest edge after the offset: (offset, after a `<br>`).
    let mut edge: Option<(usize, bool)> = None;
    let mut nearer = |o: usize, br: bool| {
        if edge.is_none_or(|(e, _)| o < e) {
            edge = Some((o, br));
        }
    };
    if let Some(l) = tree.get(p).and_then(|n| n.text_layout.as_ref()) {
        for r in l.text_ranges.iter().filter(|r| r.is_br) {
            if r.flat_end <= at {
                start = start.max(r.flat_end);
            } else {
                nearer(r.flat_end, true);
            }
        }
    }
    for (b, o) in line_boxes(tree, p) {
        if !tree.get(b).is_some_and(is_float) {
            continue;
        }
        if o <= at && o < drawn_end {
            start = start.max(o);
        } else if o > at || o >= drawn_end {
            nearer(o, false);
        }
    }
    let first = (p, start, EndSide::default());
    let last = match edge {
        Some((o, true)) => (p, o, EndSide::default()),
        Some((o, false)) => (p, o, AFTER_INLINE),
        None => cache
            .index
            .get(&p)
            .and_then(|&i| {
                (i + 1..cache.roots.len())
                    .find(|&k| cache.content[k] && !holds(tree, p, cache.roots[k]))
            })
            .map_or((p, len, AFTER_INLINE), |k| {
                (cache.roots[k], 0, EndSide::default())
            }),
    };
    (first, last)
}
