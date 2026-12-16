//! `replaceRange`'s choice of what a paste replaces: the candidate ranges and
//! how far each opens the slice.

use super::*;

/// The depths at which `from..to` covers the whole content of the node both
/// ends are in (so the node itself can be replaced), innermost first. Port of
/// `coveredDepths`.
fn covered_depths(from: &ResolvedPos, to: &ResolvedPos) -> Vec<usize> {
    let mut result = Vec::new();
    for d in (0..=from.depth().min(to.depth())).rev() {
        let start = from.start(d);
        if start + (from.depth() - d) < from.pos().0
            || to.end(d) > to.pos().0 + (to.depth() - d)
            || from.node(d).node_type().is_isolating()
            || to.node(d).node_type().is_isolating()
        {
            break;
        }
        if start == to.start(d)
            || (d == from.depth()
                && d == to.depth()
                && from.parent().is_textblock()
                && to.parent().is_textblock()
                && d > 0
                && to.start(d - 1) == start - 1)
        {
            result.push(d);
        }
    }
    result
}

/// Whether a `typ` child may be inserted in `parent` at child `index`.
fn can_insert(parent: &Node, index: usize, typ: &Node) -> bool {
    let children = parent.content().children();
    let index = index.min(children.len());
    let names: Vec<&str> = children[..index]
        .iter()
        .map(Node::type_name)
        .chain(std::iter::once(typ.type_name()))
        .chain(children[index..].iter().map(Node::type_name))
        .collect();
    parent.node_type().content_match().matches(&names)
        && typ
            .marks()
            .iter()
            .all(|m| parent.node_type().spec().marks.allows(m.type_name()))
}

/// Whether `slice` starts and ends in the same textblock, one that is not
/// [defining](crate::schema::NodeSpec::defining) (a paragraph): open at both
/// edges down the same single path of nodes, none of them defining. A
/// one-item list is not: Chrome keeps it a list (#3639). A quote around one
/// paragraph is lifted off it first (`lift_end_textblock`).
fn ends_where_it_starts(slice: &Slice) -> bool {
    if slice.open_start == 0 || slice.open_start != slice.open_end {
        return false;
    }
    let mut content = &slice.content;
    let mut node = None;
    for _ in 0..slice.open_start {
        if content.child_count() != 1 {
            return false;
        }
        let child = content.children().first().expect("one child");
        if child.node_type().spec().defining {
            return false;
        }
        content = child.content();
        node = Some(child);
    }
    node.is_some_and(Node::is_textblock)
}

/// Whether `slice` ends open in a top-level textblock that is not defining:
/// one that can take a defining textblock's place at the paste's end.
fn ends_in_plain_textblock(slice: &Slice) -> bool {
    slice.open_end == 1
        && slice
            .content
            .children()
            .last()
            .is_some_and(|n| n.is_textblock() && !n.node_type().spec().defining)
}

/// Whether `slice` starts open in a textblock, through no defining node:
/// its first textblock continues the one the paste starts in.
fn starts_in_plain_textblock(slice: &Slice) -> bool {
    let mut content = &slice.content;
    let mut node = None;
    for _ in 0..slice.open_start {
        let Some(first) = content.children().first() else {
            return false;
        };
        if first.node_type().spec().defining {
            return false;
        }
        content = first.content();
        node = Some(first);
    }
    node.is_some_and(Node::is_textblock)
}

/// Where the candidates that replace from before a defining textblock the
/// range starts at the start of are tried (`range_candidates`).
enum DefiningStart {
    /// Before every other candidate.
    First,
    /// Second, after the candidate at the range's own start (#3102's order).
    After,
}

/// Whether, and where, `range_candidates` tries replacing from before the
/// defining textblock `from` is at the start of (#3102, #3639). ProseMirror
/// never does, and left `<h2></h2>` before an `<hr>` pasted at a heading's
/// start; continuing the textblock first put `<p>X</p><p>Y</p>`'s `X` in the
/// heading and its text in `Y`'s paragraph. Chrome puts the slice's blocks
/// before the textblock, which keeps its text and markup, the paste's last
/// plain textblock joining it (`fitter`'s `Join`):
///
/// - With text of the textblock after `to`: first, unless the slice starts
///   and ends in one plain textblock (`<p>X</p>`), which continues the
///   textblock as before, as Chrome joins it.
/// - Over the whole textblock (an empty heading): first only when the slice
///   ends in a plain textblock, which then takes the heading's place, and
///   does not start in one, which would (`<hr><p>X</p>` is `<hr><h2>X</h2>`,
///   where the heading was lost). Any other slice replaces the heading, as
///   a pasted `<h3>` or list on an empty line is that block.
/// - Into a later block: after the candidate at the range's start, unless
///   the slice starts and ends in one plain textblock.
fn defining_start_kind(
    r_from: &ResolvedPos,
    r_to: &ResolvedPos,
    slice: &Slice,
) -> Option<DefiningStart> {
    let d = r_from.depth();
    let same_block = r_to.depth() == d && r_to.start(d) == r_from.start(d);
    if !same_block {
        return (!ends_where_it_starts(slice)).then_some(DefiningStart::After);
    }
    let text_after = r_to.parent_offset() < r_to.parent().content_size();
    let first = if text_after {
        !ends_where_it_starts(slice)
    } else {
        ends_in_plain_textblock(slice) && !starts_in_plain_textblock(slice)
    };
    first.then_some(DefiningStart::First)
}

/// Whether `slice` starts in a [defining](crate::schema::NodeSpec::defining)
/// node that does not continue the defining textblock `from` is in, past
/// its start: a list item, or a textblock of other markup (an `<h3>` in an
/// `<h2>`, a heading in a code block), at any of the slice's open levels
/// that does not line up with a node of its own type around `from`. Such
/// a slice goes after the text before `from`, closed at its start, and the
/// textblock is split around it, as in Chrome (#3651):
/// `<ul><li>1</li><li>2</li></ul>` in `<h2>ab|cd</h2>` is `<h2>ab</h2>`,
/// the list, `<h2>cd</h2>`, where ProseMirror put `1` in the heading.
fn starts_apart_from(r_from: &ResolvedPos, slice: &Slice) -> bool {
    let depth = r_from.depth();
    let target = r_from.parent();
    if depth == 0
        || !target.is_textblock()
        || !target.node_type().spec().defining
        || r_from.parent_offset() == 0
        || slice.open_start == 0
    {
        return false;
    }
    // The slice's open start lines up with the levels around `from` only
    // when it is open down to a textblock (a read paste always is).
    let mut path = Vec::with_capacity(slice.open_start);
    let mut content = &slice.content;
    for _ in 0..slice.open_start {
        let Some(node) = content.children().first() else {
            return false;
        };
        path.push(node);
        content = node.content();
    }
    if !path.last().is_some_and(|n| n.is_textblock()) {
        return false;
    }
    for (i, node) in path.into_iter().enumerate() {
        // The node around `from` this one lines up with, if any.
        let counterpart = (depth + 1 + i)
            .checked_sub(slice.open_start)
            .filter(|d| *d > 0)
            .map(|d| r_from.node(d));
        let lines_up = counterpart.is_some_and(|c| {
            if node.is_textblock() {
                same_markup_but_data(node, c)
            } else {
                c.node_type() == node.node_type()
            }
        });
        if node.node_type().spec().defining && !lines_up {
            return true;
        }
    }
    false
}

/// The candidate replacements for `slice` over `from..to`, best first. Port of
/// ProseMirror's `replaceRange`; see the module doc. Each candidate is
/// `(from, to, slice)` for [`fit_step`]; the caller takes the first whose step
/// applies. (ProseMirror commits to its first candidate; here a candidate
/// that does not fit — one that would need a node created — gives way to the
/// next.)
pub(crate) fn range_candidates(
    doc: &Node,
    from: usize,
    to: usize,
    slice: &Slice,
) -> Vec<(usize, usize, Slice)> {
    let mut out = Vec::new();
    let (Ok(r_from), Ok(r_to)) = (doc.resolve(Pos(from)), doc.resolve(Pos(to))) else {
        return out;
    };
    if fits_trivially(&r_from, &r_to, slice) {
        out.push((from, to, slice.clone()));
        return out;
    }

    // Positive: replace the whole node at that depth. Negative `-d`: replace
    // from before the node at depth `d` (which `from` is at the start of) to
    // `to`.
    // A slice that starts in a defining node of its own goes after the text
    // before the caret, closed at its start, before any other candidate.
    if starts_apart_from(&r_from, slice) && start_closes(slice.content.child(0), slice.open_start) {
        out.push((
            from,
            to,
            Slice::new(slice.content.clone(), 0, slice.open_end),
        ));
    }

    let mut targets: Vec<isize> = covered_depths(&r_from, &r_to)
        .into_iter()
        .map(|d| d as isize)
        .collect();
    if targets.last() == Some(&0) {
        targets.pop();
    }
    let mut preferred_target = -(r_from.depth() as isize + 1);
    targets.insert(0, preferred_target);
    let mut defining_start = None;
    let mut pos = r_from.pos().0;
    for d in (1..=r_from.depth()).rev() {
        // `pos` is where `from` would be were it at the very start of the
        // node at depth `d`, minus one: the position before that node.
        pos = pos.wrapping_sub(1);
        let node = r_from.node(d);
        let spec = node.node_type().spec();
        if spec.isolating {
            break;
        }
        if spec.defining {
            if d == r_from.depth() && node.is_textblock() && r_from.before(d) == Some(pos) {
                match defining_start_kind(&r_from, &r_to, slice) {
                    Some(DefiningStart::First) => defining_start = Some(-(d as isize)),
                    Some(DefiningStart::After) => targets.insert(1, -(d as isize)),
                    None => {}
                }
            }
            break;
        }
        if targets.contains(&(d as isize)) {
            preferred_target = d as isize;
        } else if r_from.before(d) == Some(pos) {
            targets.insert(1, -(d as isize));
        }
    }
    let preferred_index = targets
        .iter()
        .position(|t| *t == preferred_target)
        .unwrap_or(0);

    // The slice's first node at each open depth.
    let mut left: Vec<Option<Node>> = Vec::new();
    let mut content = slice.content.clone();
    for i in 0..=slice.open_start {
        let node = content.maybe_child(0).cloned();
        if i < slice.open_start
            && let Some(n) = &node
        {
            content = n.content().clone();
        }
        left.push(node);
    }
    // Back the preferred depth up over defining nodes directly above it, so
    // that the defining node comes along; a non-defining textblock is skipped.
    let mut preferred_depth = slice.open_start;
    let context = r_from.node(
        (preferred_target.unsigned_abs())
            .saturating_sub(1)
            .min(r_from.depth()),
    );
    for d in (0..slice.open_start).rev() {
        let Some(node) = &left[d] else { break };
        let defines = node.node_type().spec().defining;
        if defines && !same_markup_but_data(node, context) {
            preferred_depth = d;
        } else if defines || !node.is_textblock() {
            break;
        }
    }

    // The defining textblock's own candidates first, at every open depth;
    // then the others, the preferred target first.
    let ordered: Vec<isize> = (0..targets.len())
        .map(|i| targets[(i + preferred_index) % targets.len()])
        .collect();
    let passes: [&[isize]; 2] = match &defining_start {
        Some(start) => [std::slice::from_ref(start), &ordered],
        None => [&ordered, &[]],
    };
    for pass in passes {
        push_open_candidates(
            &mut out,
            &r_from,
            &r_to,
            slice,
            &left,
            preferred_depth,
            pass,
        );
    }

    // Nothing takes the slice's start as it is: fit it from before each
    // node the range starts at the start of, innermost first, then at the
    // range, then at each covered node, outermost first. Fitted from before
    // the textblock, what the fit places goes before it, which keeps its
    // text and markup; fitted at the range, a closed slice left an empty
    // copy of the textblock at the paste point, holding its attributes
    // too (#3101).
    let starts = defining_start
        .iter()
        .chain(targets[1..].iter().rev())
        .filter(|t| **t < 0);
    for target in starts {
        if let Some(before) = r_from.before(target.unsigned_abs()) {
            out.push((before, to, slice.clone()));
        }
    }
    let (mut a, mut b) = (from, to);
    out.push((a, b, slice.clone()));
    for target in targets.iter().rev() {
        if *target < 0 {
            continue;
        }
        let d = *target as usize;
        if let (Some(before), Some(after)) = (r_from.before(d), r_to.after(d)) {
            (a, b) = (before, after);
            out.push((a, b, slice.clone()));
        }
    }
    out
}

/// The candidates that close the slice's start at one of its open depths
/// and insert it at one of `targets`, the slice's preferred depth first:
/// `replaceRange`'s main loop.
fn push_open_candidates(
    out: &mut Vec<(usize, usize, Slice)>,
    r_from: &ResolvedPos,
    r_to: &ResolvedPos,
    slice: &Slice,
    left: &[Option<Node>],
    preferred_depth: usize,
    targets: &[isize],
) {
    let (from, to) = (r_from.pos().0, r_to.pos().0);
    let levels = slice.open_start + 1;
    for j in (0..levels).rev() {
        let open_depth = (j + preferred_depth + 1) % levels;
        let Some(insert) = &left[open_depth] else {
            continue;
        };
        for &target in targets {
            let (depth, expand) = (target.unsigned_abs(), target > 0);
            let Some(parent_depth) = depth.checked_sub(1) else {
                continue;
            };
            if parent_depth > r_from.depth() {
                continue;
            }
            let parent = r_from.node(parent_depth);
            if !can_insert(parent, r_from.index(parent_depth), insert) {
                continue;
            }
            let start = if depth > r_from.depth() {
                Some(from)
            } else {
                r_from.before(depth)
            };
            let end = if expand { r_to.after(depth) } else { Some(to) };
            // The slice's start is closed from `open_depth` down.
            let closes = left[open_depth..slice.open_start]
                .iter()
                .all(|n| n.as_ref().is_some_and(content_valid));
            if let (Some(start), Some(end), true) = (start, end, closes) {
                out.push((
                    start,
                    end,
                    Slice::new(slice.content.clone(), open_depth, slice.open_end),
                ));
            }
        }
    }
}
