//! Inline decorations over text runs: the runs a textblock's text is cut into,
//! the host each run is built as, and the pass that re-projects the decorations
//! onto them.

use super::*;

/// One [`Decoration::Inline`] flattened for the view: an absolute model range in
/// char positions plus the CSS class list to put on the host element(s) wrapping
/// it.
///
/// [`Decoration::Inline`]: rinch_editor_core::decoration::Decoration::Inline
#[derive(Clone, Debug, PartialEq)]
pub(super) struct InlineDeco {
    pub(super) from: usize,
    pub(super) to: usize,
    pub(super) class: Rc<str>,
}

/// A decorated stretch of **one** text run: local char offsets into the run's
/// text and the (possibly merged) class list for it. This is the view's
/// change-detection key for a run — [`ViewDesc::decos`] holds what is currently
/// projected, and a run whose recomputed list compares equal is not touched.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RunDeco {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) class: Rc<str>,
}

/// The inline decorations of `set`, in draw order. Widgets (and inline
/// decorations with nothing to draw — an empty range or no `class`) drop out:
/// `Decoration::inline_class` is the core's own filter, so the view never
/// matches the enum.
pub(super) fn inline_decos(set: &DecorationSet) -> Vec<InlineDeco> {
    // One allocation per distinct class in a row, not per decoration: a
    // spellchecker's thousands of marks share one (#2862).
    let mut last: Option<Rc<str>> = None;
    set.iter()
        .filter_map(|d| {
            let name = d.inline_class()?;
            let class = match &last {
                Some(c) if &**c == name => c.clone(),
                _ => {
                    let c: Rc<str> = Rc::from(name);
                    last = Some(c.clone());
                    c
                }
            };
            let (from, to) = d.range();
            Some(InlineDeco {
                from: from.0,
                to: to.0,
                class,
            })
        })
        .collect()
}

/// Clip `decos` to the text run occupying model chars `[run_from, run_from + len)`
/// and flatten them into non-overlapping, ordered stretches in run-local char
/// offsets.
///
/// Two decorations that overlap (a misspelling inside a search hit) produce one
/// stretch per distinct sub-range carrying **both** classes, so a stretch is never
/// wrapped twice; abutting stretches with an identical class list are merged back
/// into one, so the projected DOM is the minimum that expresses the decorations.
pub(super) fn run_decos<'a>(
    decos: impl IntoIterator<Item = &'a InlineDeco>,
    run_from: usize,
    len: usize,
) -> Vec<RunDeco> {
    let run_to = run_from + len;
    let mut clipped = decos.into_iter().filter_map(|d| {
        let a = d.from.max(run_from);
        let b = d.to.min(run_to);
        (a < b).then(|| (a - run_from, b - run_from, &d.class))
    });
    // One decoration over the run — a spellchecker's every squiggle — is its
    // own stretch and shares the decoration's class string (#848: this runs for
    // every decorated run on every transaction).
    let Some(first) = clipped.next() else {
        return Vec::new();
    };
    let Some(second) = clipped.next() else {
        return vec![RunDeco {
            start: first.0,
            end: first.1,
            class: first.2.clone(),
        }];
    };
    let clipped: Vec<(usize, usize, &Rc<str>)> =
        [first, second].into_iter().chain(clipped).collect();
    let mut bounds: Vec<usize> = clipped.iter().flat_map(|(a, b, _)| [*a, *b]).collect();
    bounds.sort_unstable();
    bounds.dedup();
    let mut out: Vec<RunDeco> = Vec::new();
    for w in bounds.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut classes: Vec<&Rc<str>> = clipped
            .iter()
            .filter(|(x, y, _)| *x <= a && *y >= b)
            .map(|(_, _, c)| *c)
            .collect();
        if classes.is_empty() {
            continue;
        }
        classes.dedup();
        let class: Rc<str> = match classes[..] {
            [one] => one.clone(),
            _ => Rc::from(
                classes
                    .iter()
                    .map(|c| &***c)
                    .collect::<Vec<&str>>()
                    .join(" "),
            ),
        };
        match out.last_mut() {
            Some(last) if last.end == a && last.class == class => last.end = b,
            _ => out.push(RunDeco {
                start: a,
                end: b,
                class,
            }),
        }
    }
    out
}

/// The UTF-8 byte offset of char index `i` in `text` (its length past the end).
fn byte_of_char(text: &str, i: usize) -> usize {
    text.char_indices().nth(i).map_or(text.len(), |(b, _)| b)
}

/// Build the host node a text run projects to, given the decorations over it —
/// the inner node a mark chain then wraps.
///
/// With no decorations that is a bare host **text node**, exactly as before
/// decorations existed: an undecorated document projects to byte-identical DOM.
/// With decorations it is a `<span data-pm-deco-run>` holding the run split into
/// plain text chunks and `<span data-pm-deco class="…">` segments.
///
/// **Why split the run rather than overlay it** (the alternative: absolutely
/// positioned underline divs measured from `query_selection_rects`, like the
/// selection wash). A wrapper span is what *both* backends already know how to
/// style — the web puts the consumer's CSS class straight on a real element, and
/// the native side gets the same cascade through rinch-dom — so one `class` attr
/// covers both with no per-backend painting code in the view. It also survives
/// reflow for free: an overlay would have to be re-measured after every layout,
/// on every line, and re-laid out and repainted whenever it moved (see
/// [`RinchDomEditorView::overlay_dirty`]). And it is invisible to the rest of the
/// view: an inline element contributes nothing to the inline formatting context's
/// flat text, so the caret map (`textblock_flat_byte`/`ifc_byte_to_char`, both
/// computed from the **model**) and both backends' hit-tests — which walk every
/// text node under the textblock — are unchanged by the extra nesting.
///
/// Returns the inner node and the decoration segments inside it (kept so a
/// pointer hit on one still resolves to the run: see [`find_node_by_host`]).
fn build_run_host(
    text: &str,
    decos: &[RunDeco],
    doc: &DocRef,
) -> Option<(NodeHandle, Vec<NodeHandle>)> {
    if decos.is_empty() {
        return Some((create_text(doc, text)?, Vec::new()));
    }
    let wrapper = create_element(doc, "span")?;
    wrapper.set_attribute("data-pm-deco-run", "true");
    let mut segments = Vec::with_capacity(decos.len());
    let mut at = 0usize;
    let chunk = |from: usize, to: usize| &text[byte_of_char(text, from)..byte_of_char(text, to)];
    for d in decos {
        if d.start > at
            && let Some(t) = create_text(doc, chunk(at, d.start))
        {
            wrapper.append_child(&t);
        }
        if let Some(span) = create_element(doc, "span") {
            span.set_attribute("data-pm-deco", "true");
            span.set_attribute("class", &d.class);
            if let Some(t) = create_text(doc, chunk(d.start, d.end)) {
                span.append_child(&t);
            }
            wrapper.append_child(&span);
            segments.push(span);
        }
        at = d.end;
    }
    let total = text.chars().count();
    if at < total
        && let Some(t) = create_text(doc, chunk(at, total))
    {
        wrapper.append_child(&t);
    }
    Some((wrapper, segments))
}

#[cfg(test)]
thread_local! {
    /// Test-only (#848): how many (decoration, child) range comparisons the
    /// decoration pass made — the work that used to be blocks × decorations.
    pub(crate) static DECO_RANGE_TESTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn count_deco_range_tests(n: usize) {
    DECO_RANGE_TESTS.with(|c| c.set(c.get() + n));
}

#[cfg(not(test))]
#[inline(always)]
fn count_deco_range_tests(_: usize) {}

/// Re-project the inline decorations over `desc`'s subtree. `content_start` is the
/// model position just inside `desc`'s content (0 for the root/doc). Returns
/// whether any decoration segment is projected in this subtree — the caller's
/// [`ViewDesc::has_deco`].
///
/// Writes nothing for a run whose decorations are unchanged, so this is safe to
/// run on every transaction: the per-run comparison is against
/// [`ViewDesc::decos`], and a subtree that neither holds a segment nor overlaps a
/// decoration is not even descended into.
///
/// The list is sorted by `from` once per pass and walked with a cursor beside
/// the children, which are in position order, so each level costs one check per
/// child plus one per decoration that reaches it — not children × decorations
/// (#848: a spellchecker's thousand squiggles on a long document made every
/// keystroke pay blocks × decorations range tests).
pub(super) fn sync_inline_decos(
    desc: &mut ViewDesc,
    decos: &[InlineDeco],
    content_start: usize,
    doc: &DocRef,
) -> bool {
    // Stable, so equal starts keep draw order; each entry also keeps its
    // draw-order index, which is the order a run's class list is written in.
    let mut sorted: Vec<(usize, &InlineDeco)> = decos.iter().enumerate().collect();
    sorted.sort_by_key(|(_, d)| d.from);
    sync_sorted_inline_decos(desc, &sorted, content_start, doc)
}

/// [`sync_inline_decos`] over `decos` sorted by `from`, each with its draw-order
/// index. Only the decorations that can reach `desc`'s content are passed down.
fn sync_sorted_inline_decos(
    desc: &mut ViewDesc,
    decos: &[(usize, &InlineDeco)],
    content_start: usize,
    doc: &DocRef,
) -> bool {
    let mut any = false;
    let mut pos = content_start; // the position just before the current child
    // `decos[next..]` start at or after the end of every child visited so far;
    // `live` holds, in `from` order, those started earlier that still reach
    // `pos` — together, exactly the decorations overlapping the current child.
    let mut next = 0;
    let mut live: Vec<(usize, &InlineDeco)> = Vec::new();
    for child in &mut desc.children {
        let size = child.node.node_size();
        let end = pos + size;
        count_deco_range_tests(live.len());
        live.retain(|(_, d)| d.to > pos);
        while let Some(&(i, d)) = decos.get(next) {
            count_deco_range_tests(1);
            if d.from >= end {
                break;
            }
            if d.to > pos {
                live.push((i, d));
            }
            next += 1;
        }
        // `has_deco` is what makes the skip sound in the other direction: a subtree
        // no decoration reaches any more still has to be visited to *take its
        // segments off*.
        if !live.is_empty() || child.has_deco {
            if child.is_text {
                let len = child.node.text().map_or(0, |t| t.chars().count());
                let run = if live.len() < 2 {
                    run_decos(live.iter().map(|(_, d)| *d), pos, len)
                } else {
                    let mut drawn = live.clone();
                    drawn.sort_unstable_by_key(|(i, _)| *i);
                    run_decos(drawn.into_iter().map(|(_, d)| d), pos, len)
                };
                apply_run_decos(child, run, doc);
                child.has_deco = !child.decos.is_empty();
            } else {
                child.has_deco = sync_sorted_inline_decos(child, &live, pos + 1, doc);
            }
        }
        any |= child.has_deco;
        pos = end;
    }
    any
}

/// Project `next` over the text run `desc`, replacing the run's inner host node
/// with the shape [`build_run_host`] builds for it. A no-op when the run's
/// decorations are unchanged — the one place the decoration pass writes to the
/// host.
fn apply_run_decos(desc: &mut ViewDesc, next: Vec<RunDeco>, doc: &DocRef) {
    if desc.decos == next {
        return;
    }
    let Some((inner, segments)) = build_run_host(desc.node.text().unwrap_or(""), &next, doc) else {
        return;
    };
    // In place, inside the run's mark wrappers, which keep their identity
    // while its content is swapped underneath.
    desc.dom.replace_with(&inner);
    // `replace_with` detaches the node it displaces and nothing can show it again
    // (issue #719) — and this is a per-keystroke path on a decorated run.
    desc.dom.discard();
    desc.dom = inner;
    desc.segments = segments;
    desc.decos = next;
}
