//! A text write that leaves its box's size alone lays out nothing above the
//! box (#3313).
//!
//! A text write used to mark its box dirty in Taffy, and with it every
//! ancestor up to the root: the next resolve ran the root compute, which
//! re-ran each ancestor's algorithm, asked the box its sizes again, and read
//! every layout back. A dashboard rewriting seventy figures a second paid
//! that whole relayout every frame, for boxes that came out the size they
//! were.
//!
//! Now a write to the text of a box that can be checked
//! ([`RinchDocument::checkable_text_leaf`]) marks nothing in Taffy. It drops
//! the box's text layout and measured sizes, as before, and leaves the box on
//! `Invalidation::text_checks`. The next resolve measures it again, with the
//! root compute's own measure function, under every input its
//! `MeasureLog` (`node/layout_tree/measure_log.rs`) holds: each question
//! an ancestor asked it since its cache was last emptied, with the answer it
//! got ([`changed_answers`]). If every answer is the same, every cached
//! result above the box still holds, and nothing is marked: the resolve takes
//! its text-only path, which rebuilds the dirty roots' lines at the sizes
//! they have. If any answer changed, the box is marked dirty and the resolve
//! runs the compute, as it did before.
//!
//! The first write to a text arms its box's log and relays out as before: a
//! log must start with the box's cache empty, so that it holds every answer
//! anything above computes from. A document whose text never changes keeps
//! no log.

use crate::RinchDocument;
use crate::node::{DisplayMode, LayoutTree, NodeContext, NodeKind, RawNodeId};

/// The measures a check took of leaves, each from the first logged input up
/// to the first whose answer changed: what the compute that follows would
/// measure first, for the new text.
pub(crate) type Answers = Vec<(taffy::LayoutInput, taffy::LayoutOutput)>;

/// The most entries a list the check keeps between resolves keeps room
/// for: enough for a dashboard's worth of writes a frame, so a steady frame
/// allocates none of them again (#3316), while one burst of thousands of
/// writes does not keep its room for the life of the document.
pub(crate) const KEPT_ROOM: usize = 256;

/// Empty `list`, keeping room for at most [`KEPT_ROOM`] entries.
pub(crate) fn empty_keeping_room<T>(list: &mut Vec<T>) {
    list.clear();
    list.shrink_to(KEPT_ROOM);
}

/// The leaves a check found changed, or could not check, each with the
/// answers it took of it ([`changed_answers`]). One buffer holds every
/// leaf's answers, and both are kept across resolves
/// (`Invalidation::text_check_changes`): a frame rewriting sixty figures
/// allocated a list of answers per figure, and grew both lists, every frame
/// (#3316).
#[derive(Debug, Default)]
pub(crate) struct ChangedLeaves {
    /// Each leaf, with the range of [`answers`](Self::answers) it took.
    pub(crate) leaves: Vec<(taffy::NodeId, std::ops::Range<usize>)>,
    /// The answers of every leaf in [`leaves`](Self::leaves), in its order.
    pub(crate) answers: Answers,
}

impl ChangedLeaves {
    /// Empty, keeping room for [`KEPT_ROOM`] entries in each list.
    pub(crate) fn clear(&mut self) {
        empty_keeping_room(&mut self.leaves);
        empty_keeping_room(&mut self.answers);
    }

    /// Check `leaf` ([`changed_answers`]), and keep it if it changed.
    pub(crate) fn check<M>(&mut self, taffy: &LayoutTree, leaf: taffy::NodeId, measure: &mut M)
    where
        M: FnMut(
            taffy::LayoutInput,
            taffy::NodeId,
            Option<&NodeContext>,
            &taffy::Style,
            Option<&mut taffy::BlockContext<'_>>,
        ) -> taffy::LayoutOutput,
    {
        let start = self.answers.len();
        if changed_answers(taffy, leaf, measure, &mut self.answers) {
            self.leaves.push((leaf, start..self.answers.len()));
        }
    }
}

/// Measure leaf `leaf` again under every input its log holds, and say
/// whether any answer differs from the one logged: `false` if none does, or
/// `true` with the answers taken up to the first that changed pushed onto
/// `taken`. A box that keeps no valid log or has gained children answers
/// `true` and pushes nothing. `taken` is as it was when the answer is
/// `false`.
pub(crate) fn changed_answers<M>(
    taffy: &LayoutTree,
    leaf: taffy::NodeId,
    measure: &mut M,
    taken: &mut Answers,
) -> bool
where
    M: FnMut(
        taffy::LayoutInput,
        taffy::NodeId,
        Option<&NodeContext>,
        &taffy::Style,
        Option<&mut taffy::BlockContext<'_>>,
    ) -> taffy::LayoutOutput,
{
    // An empty log is a box whose cache was emptied since the last compute
    // (a restyle that re-shapes its text marks it without laying out): its
    // ancestors' answers are older than anything it could be compared with.
    let Some(log) = taffy
        .measure_log(leaf)
        .filter(|l| l.valid && !l.entries.is_empty())
    else {
        return true;
    };
    if taffy.child_count(leaf) != 0 {
        return true;
    }
    let Ok(style) = taffy.style(leaf) else {
        return true;
    };
    let context = taffy.get_node_context(leaf);
    // In the order they were logged, which ends with the box's current final
    // layout (`MeasureLog::record`): what a final layout notes on the way
    // (its containing block's height, `note_containing_block_height`) is
    // that one's.
    let start = taken.len();
    for &(input, output) in &log.entries {
        let answer = measure(input, leaf, context, style, None);
        taken.push((input, answer));
        if answer != output {
            return true;
        }
    }
    taken.truncate(start);
    false
}

impl RinchDocument {
    /// Write `text` into text node `n` without marking its box in Taffy, if
    /// the box can be checked; `false` (nothing done) if the caller must take
    /// the ordinary path. Arms the box's log on the way, the first time.
    pub(crate) fn write_text_checked(&mut self, n: RawNodeId, text: &str) -> bool {
        let node = &self.tree.nodes[n];
        let NodeKind::Text(t) = &node.kind else {
            return false;
        };
        // Text that appears, goes or becomes white space can change the
        // boxes there are (`:empty`, a grid's hidden run, a table host): the
        // ordinary path sees to those.
        if t.content.is_empty()
            || text.is_empty()
            || crate::ifc::is_white_space_text(node)
            || crate::ifc::is_white_space_only(text)
        {
            return false;
        }
        let Some((leaf, root)) = self.checkable_text_leaf(n) else {
            return false;
        };
        if !self
            .tree
            .taffy
            .measure_log(leaf)
            .is_some_and(|log| log.valid)
        {
            // Armed with its cache emptied here, whatever the ordinary path
            // goes on to mark.
            self.tree.taffy.arm_measure_log(leaf);
            let _ = self.tree.taffy.mark_dirty(leaf);
            return false;
        }

        // What the ordinary path does for a write that keeps the boxes there
        // are, but for the Taffy marks.
        self.tree.hit_cache.invalidate();
        if let Some(parent) = self.tree.nodes[n].parent {
            self.note_dir_auto_content(parent);
        }
        if let NodeKind::Text(t) = &mut self.tree.nodes[n].kind {
            t.content = text.to_string();
        }
        if let Some(root) = root {
            self.tree.nodes[root].text_layout = None;
            self.tree.ifc.dirty_ifc_text_roots.insert(root);
            self.tree.forget_ifc_measures(root);
        }
        self.tree.invalidation.text_checks.push(leaf);
        self.push_dirty(n);
        self.note_select_content_changed(n);
        true
    }

    /// The box a write to text node `n` can be checked at, and the IFC root
    /// it is the text of (`None` for a flex or grid item's own text, whose
    /// box is a text leaf): a Taffy leaf whose answers are its text's alone.
    ///
    /// Not one: text in or under an atomic inline (sized by its own passes,
    /// which a root compute never reaches, #661), a root beside out-of-flow
    /// children (its #466 measure leaf has a parent whose layout places
    /// them), a root that holds anything but text and plain inline elements
    /// (an atomic inline, a float or an absolute box moves with the text, and
    /// is placed by passes the check does not run), a virtualized block, a
    /// table's own text, and a `<style>`'s.
    fn checkable_text_leaf(&self, n: RawNodeId) -> Option<(taffy::NodeId, Option<RawNodeId>)> {
        let nodes = &self.tree.nodes;
        let parent = nodes[n].parent?;
        if nodes[parent].tag() == Some("style")
            || Self::table_of(&self.tree, parent).is_some()
            || !self.tree.blocks.line_clamp_roots.is_empty()
        {
            return None;
        }
        let mut at = Some(parent);
        while let Some(id) = at {
            let a = nodes.get(id)?;
            if a.display_mode.is_atomic_inline() || a.estimated_height.is_some() {
                return None;
            }
            at = a.parent;
        }
        let taffy = &self.tree.taffy;
        let leaf_of = |id: RawNodeId, want: &dyn Fn(&NodeContext) -> bool| {
            let leaf = taffy.taffy_of_node(id)?;
            (taffy.child_count(leaf) == 0 && taffy.get_node_context(leaf).is_some_and(want))
                .then_some(leaf)
        };
        if let Some(leaf) = leaf_of(n, &|c| matches!(c, NodeContext::Text(t) if *t == n)) {
            return Some((leaf, None));
        }
        let root = nodes[n].ifc_root?;
        if !nodes.get(root)?.is_element()
            || taffy.measure_leaf_of(root).is_some()
            || !self.holds_only_text(root)
        {
            return None;
        }
        let leaf = leaf_of(
            root,
            &|c| matches!(c, NodeContext::InlineRoot(r) if *r == root),
        )?;
        Some((leaf, Some(root)))
    }

    /// Whether everything under `root` is text or a plain inline element:
    /// in flow, not floated, with no box of its own.
    ///
    /// Asked on every checked write, so it reads the child lists in place:
    /// only an inline element allocates, to be walked into after (#3316).
    fn holds_only_text(&self, root: RawNodeId) -> bool {
        let nodes = &self.tree.nodes;
        // The inline elements whose children are still to be read.
        let mut elements: Vec<RawNodeId> = Vec::new();
        let mut parent = root;
        loop {
            for &id in &nodes[parent].children {
                let Some(m) = nodes.get(id) else {
                    return false;
                };
                match &m.kind {
                    NodeKind::Text(_) => {}
                    NodeKind::Element(_) => {
                        if m.display_mode != DisplayMode::Inline
                            || m.is_out_of_flow()
                            || m.computed_style.float != taffy::Float::None
                            || self.tree.taffy.taffy_of_node(id).is_some()
                        {
                            return false;
                        }
                        elements.push(id);
                    }
                    _ => return false,
                }
            }
            match elements.pop() {
                Some(next) => parent = next,
                None => return true,
            }
        }
    }

    /// Check the boxes text writes left (see the module docs): mark the ones
    /// whose answers changed dirty, and set `layout_dirty` if there are any.
    /// Returns whether any box was checked unchanged, whose scroll range the
    /// caller must clamp as a layout would.
    pub(crate) fn check_text_writes(&mut self) -> bool {
        use crate::perf::Counter;
        // Only this resolve's compute may keep a root's sizes on the check's
        // word: one in a later resolve keeps nothing it did not measure.
        self.tree.ifc.measured_since_write.clear();
        if self.tree.invalidation.text_checks.is_empty() {
            return false;
        }
        // Both lists are handed back, emptied, at the end: a steady frame
        // of text writes allocates neither again (#3316, `KEPT_ROOM`).
        let mut leaves = std::mem::take(&mut self.tree.invalidation.text_checks);
        leaves.sort_unstable_by_key(|&leaf| u64::from(leaf));
        leaves.dedup();
        leaves.retain(|&leaf| self.tree.taffy.box_of(leaf).is_some());
        let mut changed = std::mem::take(&mut self.tree.invalidation.text_check_changes);
        // A structural pass can change what holds the text, and lays out
        // again what it touches anyway: the check is for a tree whose shape
        // stands.
        if self.tree.ifc.ifc_dirty || !self.tree.ifc.ifc_seeds.is_empty() {
            changed
                .leaves
                .extend(leaves.drain(..).map(|leaf| (leaf, 0..0)));
        } else if !leaves.is_empty() {
            let layouts = self.run_taffy_check(&leaves, &mut changed);
            // The roots it measured hold the new text's sizes only, for the
            // compute that follows if any answer changed.
            if !changed.leaves.is_empty() {
                let taffy = &self.tree.taffy;
                let measured =
                    leaves
                        .iter()
                        .filter_map(|&leaf| match taffy.get_node_context(leaf) {
                            Some(NodeContext::InlineRoot(root)) => Some(*root),
                            _ => None,
                        });
                self.tree.ifc.measured_since_write.extend(measured);
            }
            // A text leaf is painted from the layout its measure built.
            self.copy_cached_text_layouts(layouts);
        }
        let unchanged = leaves.len() - changed.leaves.len().min(leaves.len());
        self.tree
            .perf
            .add(Counter::TextWritesCutOff, unchanged as u64);
        self.tree
            .perf
            .add(Counter::TextWritesRelaidOut, changed.leaves.len() as u64);
        for (leaf, answers) in &changed.leaves {
            let _ = self.tree.taffy.mark_dirty(*leaf);
            // The answers the check took are the new text's: the compute
            // finds them in the box's cache rather than shaping again, and
            // the log starts again from them, as it would have from the
            // compute's own measures.
            self.tree
                .taffy
                .seed_measures(*leaf, &changed.answers[answers.clone()]);
        }
        if !changed.leaves.is_empty() {
            self.tree.invalidation.layout_dirty = true;
        }
        // Nothing above writes text, so nothing was queued meanwhile.
        debug_assert!(self.tree.invalidation.text_checks.is_empty());
        empty_keeping_room(&mut leaves);
        changed.clear();
        self.tree.invalidation.text_checks = leaves;
        self.tree.invalidation.text_check_changes = changed;
        unchanged > 0
    }
}
