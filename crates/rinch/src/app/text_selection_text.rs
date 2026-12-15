//! What a read-only selection holds, as Chrome has it: the selectable
//! roots of a document in order ([`RootsCache`]), which of them have text
//! ([`has_content`]), and the parts of each a selection keeps
//! ([`kept_ranges`]: not hidden text, not `user-select: none` text, not a
//! list marker), and the part of that a root's lines draw
//! ([`rendered_ranges`], [`rendered_span`]: without the white space a line
//! drops at its start and end). What a copy writes is `text_selection_copy`.

use std::collections::HashMap;

use rinch_dom::computed_style::{UserSelectValue, VisibilityValue, WhiteSpaceValue};

use super::text_selection_copy::work;

use super::text_selection_roots::selectable_roots;

/// The document's selectable IFC roots in order, with their painted boxes,
/// for one generation of the hit cache (a layout or a scroll moves it): a
/// drag reads them on every move.
pub(crate) struct RootsCache {
    pub(crate) generation: u64,
    pub(crate) roots: Vec<u64>,
    pub(crate) index: HashMap<u64, usize>,
    pub(crate) boxes: Vec<(f32, f32, f32, f32)>,
    /// Whether each root has something a selection takes ([`has_content`]).
    pub(crate) content: Vec<bool>,
}

impl RootsCache {
    pub(crate) fn build(tree: &rinch_dom::NodeTree) -> Self {
        let roots = selectable_roots(tree, tree.root_id);
        let index = roots.iter().enumerate().map(|(i, &r)| (r, i)).collect();
        let boxes = roots
            .iter()
            .map(|&r| super::hit_testing::painted_element_box(tree, r))
            .collect();
        let content = roots.iter().map(|&r| has_content(tree, r)).collect();
        Self {
            generation: tree.hit_cache.generation(),
            roots,
            index,
            boxes,
            content,
        }
    }

    pub(crate) fn current(&self, tree: &rinch_dom::NodeTree) -> bool {
        self.generation == tree.hit_cache.generation()
    }

    /// The root nearest the window point `(x, y)`: nearest in `y` first (a
    /// root level with it is nearest), then in `x`. As a browser extends a
    /// selection into the space beside, between or below text.
    pub(crate) fn nearest(&self, x: f32, y: f32) -> Option<u64> {
        let gap = |lo: f32, len: f32, v: f32| (lo - v).max(v - (lo + len)).max(0.0);
        self.roots
            .iter()
            .zip(&self.boxes)
            .zip(&self.content)
            .filter(|(_, has)| **has)
            .map(|((&r, &(bx, by, bw, bh)), _)| (gap(by, bh, y), gap(bx, bw, x), r))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(.., r)| r)
    }
}

/// Whether IFC root `root` has text a selection takes: something drawn,
/// not only the white space its lines drop (a `<br>` and a no-break space
/// are text). Mail is full of roots that hold nothing but the white space
/// between its tables and columns, or only a picture; Chrome passes them, so
/// a selection does too: they are not highlighted, and a drag is not drawn
/// to them.
pub(crate) fn has_content(tree: &rinch_dom::NodeTree, root: u64) -> bool {
    rendered_span(tree, root).is_some()
}

/// Whether the text of `text_node` is left out of a selection: generated
/// content, drawn hidden (`visibility` inherits, so the text's own element
/// says; a visible child of a hidden span is kept), or not selectable: the
/// nearest `user-select` that is not `auto`, at or above its element, says
/// `none`, or none says anything (rinch reads that as `none`). Read past the
/// text's root: `user-select: text` inside a `user-select: none`
/// inline-block is selectable (review of #2249).
fn left_out(tree: &rinch_dom::NodeTree, text_node: u64) -> bool {
    let parent = tree.get(text_node).and_then(|n| n.parent);
    if let Some(p) = parent.and_then(|p| tree.get(p))
        && p.computed_style.visibility != VisibilityValue::Visible
    {
        return true;
    }
    let mut id = parent;
    while let Some(i) = id {
        let Some(n) = tree.get(i) else {
            return true;
        };
        // Generated content (a list marker, `::before`) is no document text.
        if n.is_pseudo_element {
            return true;
        }
        match n.computed_style.user_select {
            UserSelectValue::Auto => {}
            UserSelectValue::None => return true,
            _ => return false,
        }
        id = n.parent;
    }
    true
}

/// The byte ranges of `root`'s text in `start..end` that a selection keeps:
/// its text nodes' text, but not text that is hidden or `user-select: none`
/// (nor a list marker, which is no text node's). Adjacent ranges merge.
pub(crate) fn kept_ranges(
    tree: &rinch_dom::NodeTree,
    root: u64,
    start: usize,
    end: usize,
) -> Vec<(usize, usize)> {
    let Some(layout) = tree.get(root).and_then(|n| n.text_layout.as_ref()) else {
        // A text leaf is one text node's text (#1692).
        let len = super::text_selection_roots::root_len(tree, root);
        let (start, end) = (start.min(end), end.max(start).min(len));
        return if start < end && !left_out(tree, root) {
            vec![(start, end)]
        } else {
            Vec::new()
        };
    };
    let (start, end) = (
        start.min(end),
        end.max(start).min(layout.text_content.len()),
    );
    if start >= end {
        return Vec::new();
    }
    if layout.text_ranges.is_empty() {
        return vec![(start, end)];
    }
    let mut out: Vec<(usize, usize)> = Vec::new();
    for r in &layout.text_ranges {
        super::text_selection_copy::work(1);
        let (a, b) = (r.flat_start.max(start), r.flat_end.min(end));
        if a >= b || left_out(tree, r.node_id) {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.1 == a => last.1 = b,
            _ => out.push((a, b)),
        }
    }
    out
}

/// The ranges of `root`'s text in `start..end` a copy writes: its kept text
/// ([`kept_ranges`]) without the white space a line drops at the root's start
/// and end (a `<br>`'s line break, and a `pre-line` one, stay).
pub(crate) fn rendered_ranges(
    tree: &rinch_dom::NodeTree,
    root: u64,
    start: usize,
    end: usize,
) -> Vec<(usize, usize)> {
    let Some((lo, hi)) = rendered_span(tree, root) else {
        return Vec::new();
    };
    kept_ranges(tree, root, start.max(lo), end.min(hi))
}

/// The part of `root`'s text that is drawn: from its first character that
/// is not white space its lines drop, or its first atomic inline, to just
/// after its last such character or its last atomic inline. `None` when it
/// is empty (white space only, or a lone picture).
pub(crate) fn rendered_span(tree: &rinch_dom::NodeTree, root: u64) -> Option<(usize, usize)> {
    let n = tree.get(root)?;
    let Some(layout) = n.text_layout.as_ref() else {
        return leaf_span(tree, root);
    };
    let text = &layout.text_content;
    // Each text's own `white-space` (its element's), and whether it is a
    // `<br>`'s line break.
    let ranges: Vec<(usize, usize, bool, WhiteSpaceValue)> = layout
        .text_ranges
        .iter()
        .map(|r| {
            let ws = tree
                .get(r.node_id)
                .and_then(|t| t.parent)
                .and_then(|p| tree.get(p))
                .map_or(n.computed_style.white_space, |e| {
                    e.computed_style.white_space
                });
            (r.flat_start, r.flat_end, r.is_br, ws)
        })
        .collect();
    // Whether character `c` at `i`, in text range `at`, is white space the
    // lines drop.
    let drops = |c: char, at: Option<&(usize, usize, bool, WhiteSpaceValue)>| -> bool {
        if at.is_some_and(|r| r.2) {
            return false;
        }
        match at.map_or(n.computed_style.white_space, |r| r.3) {
            WhiteSpaceValue::Pre | WhiteSpaceValue::PreWrap | WhiteSpaceValue::BreakSpaces => false,
            WhiteSpaceValue::PreLine => matches!(c, ' ' | '\t'),
            WhiteSpaceValue::Normal | WhiteSpaceValue::NoWrap => {
                matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
            }
        }
    };
    // From the start, a cursor over the ranges (in text order) rather than a
    // search per character.
    let mut j = 0;
    let first = text.char_indices().find(|&(i, c)| {
        work(1);
        while ranges.get(j).is_some_and(|r| r.1 <= i) {
            work(1);
            j += 1;
        }
        !drops(c, ranges.get(j).filter(|r| r.0 <= i))
    });
    // And from the end.
    let mut j = ranges.len();
    let last = text.char_indices().rev().find(|&(i, c)| {
        work(1);
        while j > 0 && ranges[j - 1].0 > i {
            work(1);
            j -= 1;
        }
        !drops(c, j.checked_sub(1).map(|k| &ranges[k]).filter(|r| r.1 > i))
    });
    // An atomic inline is drawn too: the white space between two is kept
    // (Chrome writes the " " between two `inline-block` columns), and only
    // what is before the first and after the last thing drawn is dropped.
    let boxes = || layout.atomic_inline_offsets();
    let first = first.map(|(i, _)| i).into_iter().chain(boxes()).min()?;
    let last = last
        .map(|(i, c)| i + c.len_utf8())
        .into_iter()
        .chain(boxes())
        .max()?;
    (first < last).then_some((first, last))
}

/// [`rendered_span`] for text leaf `id`: its text but the spaces its
/// lines drop at its start and end, by its element's `white-space`.
fn leaf_span(tree: &rinch_dom::NodeTree, id: u64) -> Option<(usize, usize)> {
    let text = super::text_selection_roots::root_text(tree, id)?;
    let ws = tree
        .get(id)
        .and_then(|n| n.parent)
        .and_then(|p| tree.get(p))
        .map_or(WhiteSpaceValue::Normal, |e| e.computed_style.white_space);
    let drops = |c: char| match ws {
        WhiteSpaceValue::Pre | WhiteSpaceValue::PreWrap | WhiteSpaceValue::BreakSpaces => false,
        WhiteSpaceValue::PreLine => matches!(c, ' ' | '\t'),
        WhiteSpaceValue::Normal | WhiteSpaceValue::NoWrap => {
            matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
        }
    };
    let trimmed = text.trim_start_matches(drops);
    let lo = text.len() - trimmed.len();
    let hi = lo + trimmed.trim_end_matches(drops).len();
    (lo < hi).then_some((lo, hi))
}
