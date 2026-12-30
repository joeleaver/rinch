//! Building and diffing the [`ViewDesc`] tree: the projection's walks that
//! recurse once per level of the document.
//!
//! **Each recursive function keeps a small frame** (#3439). The document can be
//! [`MAX_DEPTH`](rinch_editor_core::serialize) levels deep, and a view level is
//! one recursion of [`ViewDesc::build`], or of [`ViewDesc::update`] and
//! [`ViewDesc::diff_children`] (with [`ViewDesc::diff_stretch_keyed`] where a
//! node view is inside). An unoptimized build gives every local and temporary
//! of a function its own stack slot for the whole call, so a recursive function
//! that also does its level's own work pays for all of that work's temporaries
//! at every level. A level of `update` and `diff_children` took 7 KB and one
//! of `build` 2.7 KB on x86-64 with debug info, so editing a document of nested lists at the limit
//! needed 2.7 MB of stack and mounting it 1.1 MB: past a spawned thread's 2 MiB
//! and the 1 MiB of a browser's wasm stack or a Windows main thread. So each
//! recursive function holds only what is live across the call into the level
//! below, and the rest of its level's work is in a helper that returns before
//! that call (`build_host`, `build_finish`, `patch_shallow`, `finish_patch`,
//! `diff_plan`, `replace_child`, `splice_rest`, and the `Keyed` steps), and no
//! `ViewDesc` passes by value through a recursive frame: each is built into,
//! and patched in, the `Vec` that keeps it. Now every case the test runs fits
//! in 480 KB but nested `<ul><ul>`, whose paste needs about 720 KB for the
//! reader.
//! Pinned by `tests/it/view_depth_stack.rs`.

use std::collections::HashSet;

use super::*;

/// What [`ViewDesc::patch_shallow`] decided.
enum Patch {
    /// The answer [`ViewDesc::update`] returns, with no children to diff.
    Done(bool),
    /// The element is patched; its children are diffed next. `replace_spans`:
    /// a table whose spans changed, read before `self.node` is replaced.
    Children { replace_spans: bool },
}

/// [`ViewDesc::diff_children`]'s plan: where every old and new child stands,
/// and the changed stretch `old[start..old_end]` → `new[start..new_end]`.
pub(super) struct DiffPlan {
    pub(super) start: usize,
    pub(super) old_end: usize,
    pub(super) new_end: usize,
    /// Where each old child stood in the old document, for `Cx::same_place`.
    pub(super) old_at: Vec<usize>,
    pub(super) new_at: Vec<usize>,
    /// The keys of views' nodes that stand more than once (`twice_keys`).
    pub(super) twice: HashSet<usize>,
}

impl DiffPlan {
    /// How many children the stretch patches in place, position by position.
    fn common(&self) -> usize {
        (self.old_end - self.start).min(self.new_end - self.start)
    }
}

impl ViewDesc {
    /// Build a descriptor (and its host subtree, including inline mark wrappers)
    /// for `node`.
    pub(super) fn build(node: &Node, cx: &mut Cx) -> Option<ViewDesc> {
        let mut out = Vec::with_capacity(1);
        Self::build_into(node, cx, &mut out, None);
        out.pop()
    }

    /// [`Self::build`], recursively: `node`'s descriptor is pushed onto `out`,
    /// and its host appended to `parent` when there is one. Nothing is pushed
    /// if the document has been dropped. A descriptor is never held in this
    /// frame, only in `out`: a `ViewDesc` returned by value takes a slot of its
    /// size in each frame it passes through.
    pub(super) fn build_into(
        node: &Node,
        cx: &mut Cx,
        out: &mut Vec<ViewDesc>,
        parent: Option<&NodeHandle>,
    ) {
        let Some(dom) = Self::build_host(node, cx) else {
            return;
        };
        let mut children = Vec::new();
        if node.text().is_none() {
            // A textblock's inline children are placed with their mark
            // wrappers by `regroup_inline`, in `build_finish`.
            let host = (!node.is_textblock()).then_some(&dom);
            children.reserve_exact(node.child_count());
            for i in 0..node.child_count() {
                ViewDesc::build_into(node.child(i), cx, &mut children, host);
            }
        }
        Self::build_finish(node, dom, children, cx, out, parent);
    }

    /// [`Self::build`]'s host node for `node`: a text node, or an element with
    /// its attributes. `None` if the document has been dropped.
    fn build_host(node: &Node, cx: &Cx) -> Option<NodeHandle> {
        if let Some(text) = node.text() {
            return create_text(cx.doc, text);
        }
        let el = create_element(cx.doc, &node_dom_tag(node))?;
        apply_element_attrs(&el, node, None);
        Some(el)
    }

    /// [`Self::build_into`]'s descriptor, once `node`'s children are built:
    /// its host appended to `parent`, and the descriptor pushed onto `out`.
    fn build_finish(
        node: &Node,
        dom: NodeHandle,
        children: Vec<ViewDesc>,
        cx: &mut Cx,
        out: &mut Vec<ViewDesc>,
        parent: Option<&NodeHandle>,
    ) {
        let is_text = node.text().is_some();
        let slot = if is_text {
            None
        } else {
            cx.slot_for(node, &dom)
        };
        let has_view = slot.is_some() || children.iter().any(|c| c.has_view);
        let mut desc = ViewDesc {
            slot,
            has_view,
            node: node.clone(),
            dom,
            wraps: Vec::new(),
            inline_wrappers: Vec::new(),
            deferred: Vec::new(),
            children,
            is_text,
            // A freshly built run carries no decorations; the decoration pass that
            // runs right after the document diff puts them back on.
            decos: Vec::new(),
            segments: Vec::new(),
            has_deco: false,
            host_decos: HostDecos::default(),
            has_node_deco: false,
            trailing_break: None,
            grid_placement: None,
        };
        if desc.node.is_textblock() {
            desc.regroup_inline(cx);
        }
        desc.sync_trailing_break(cx.doc);
        if rinch_editor_core::tables::is_table(&desc.node) {
            desc.sync_table_spans();
        }
        if let Some(parent) = parent {
            parent.append_child(&desc.dom);
        }
        out.push(desc);
    }

    /// Patch this descriptor in place to project `new`. Returns `false` if the
    /// kinds are incompatible (text vs element, a different node type or element
    /// tag) or the mark set changed (the run wants other wrappers: it is
    /// rebuilt, and its textblock's [`Self::regroup_inline`] places the new
    /// node, #1833), and the caller must replace the whole subtree instead.
    ///
    /// `pos` is the position just before `new` in the new document. A node a
    /// view is mounted for ([`Self::slot`]) is patched in place only when it is
    /// the same node: the same `Rc`, or one whose attributes a `SetNodeAttrStep`
    /// changed ([`Cx::kept`]) — never a different node that happens to stand at
    /// its place (decision (d)); then `false` rebuilds it, and its view is
    /// remounted.
    ///
    /// `old_pos` is the position just before this descriptor's node in the old
    /// document, for [`Cx::same_place`].
    pub(super) fn update(&mut self, new: &Node, cx: &mut Cx, pos: usize, old_pos: usize) -> bool {
        let replace_spans = match self.patch_shallow(new, cx, pos, old_pos) {
            Patch::Done(answer) => return answer,
            Patch::Children { replace_spans } => replace_spans,
        };
        let regroup = self.diff_children(new, cx, pos + 1, old_pos + 1);
        self.finish_patch(new, cx, regroup, replace_spans);
        true
    }

    /// [`Self::update`] up to the children: everything decided by this node
    /// alone.
    fn patch_shallow(&mut self, new: &Node, cx: &mut Cx, pos: usize, old_pos: usize) -> Patch {
        // Fast path: same persistent subtree — nothing changed (design A12).
        if self.node.same_ref(new) {
            return Patch::Done(true);
        }
        // A descriptor with no view is never patched into a node a view draws: it
        // would get no slot, and the node no view (a task list, whose host is a
        // `div` as an embed's is, replaced by an embed at its place — review 2 of
        // #1575).
        if self.slot.is_none() && cx.claims(new) {
            return Patch::Done(false);
        }
        if let Some(slot) = &self.slot {
            if self.node.type_name() != new.type_name()
                || self.node.marks() != new.marks()
                || !cx
                    .kept
                    .iter()
                    .any(|k| k.pos == pos && k.old_pos == old_pos && k.old.same_ref(&self.node))
            {
                return Patch::Done(false);
            }
            self.host_decos.lift_attrs(&self.dom);
            if slot.has_view_host() {
                apply_view_host_attrs(&self.dom, new, Some(&self.node));
            } else {
                apply_element_attrs(&self.dom, new, Some(&self.node));
            }
            slot.set_node(new.clone());
            cx.work.push(Work::Sync(slot.clone()));
            self.node = new.clone();
            return Patch::Done(true);
        }
        // A changed mark set wants other wrappers: rebuild, and the parent's
        // `regroup_inline` places the new node in them (#1833). A rebuilt
        // node is detached, so it goes into a new wrapper before that wrapper
        // is attached — fewer host mutations than moving the old one. (Blocks
        // are always unmarked.)
        if self.node.marks() != new.marks() {
            return Patch::Done(false);
        }
        if new.is_text() {
            if !self.is_text {
                return Patch::Done(false);
            }
            if self.node.text() != new.text() {
                // A *decorated* run's `dom` is the wrapper span holding its
                // segments, not a text node — the text has to be re-split, so
                // rebuild the run wholesale and let the decoration pass re-apply.
                if !self.decos.is_empty() {
                    return Patch::Done(false);
                }
                self.dom.set_text(new.text().unwrap_or(""));
            }
            self.node = new.clone();
            return Patch::Done(true);
        }
        // Element: the node type and the tag must match to patch in place. The
        // type, not only the tag: `div` hosts several types (a task list, a
        // task item, an embed no view claims, an app's block leaf), and a host
        // patched into another type would keep its `data-pm-type` — the attrs
        // are rewritten only when they differ, and are empty on both sides
        // (review 3 of #1575, F2).
        if self.is_text
            || self.node.type_name() != new.type_name()
            || node_dom_tag(&self.node) != node_dom_tag(new)
        {
            return Patch::Done(false);
        }
        // Re-apply element attrs when the node's own attrs changed, OR when it is a
        // `table` whose column count changed: a table's `grid-template-columns` is
        // derived from its column count (its *content*), not its attrs, so a column
        // add/remove must refresh it. Gating on the count (rather than any table edit)
        // avoids a full table restyle on every keystroke inside a cell.
        let table_cols_changed = new.type_name() == "table"
            && rinch_editor_core::tables::column_count(&self.node)
                != rinch_editor_core::tables::column_count(new);
        if self.node.attrs() != new.attrs() || table_cols_changed {
            self.host_decos.lift_attrs(&self.dom);
            apply_element_attrs(&self.dom, new, Some(&self.node));
        }
        // A cell's placement is its rectangle in the whole table's map, so a
        // span or a row anywhere in the table can move it; and a cell host
        // built by this diff has no placement yet.
        Patch::Children {
            replace_spans: rinch_editor_core::tables::is_table(new)
                && !same_table_spans(&self.node, new),
        }
    }

    /// [`Self::update`] after the children are diffed.
    fn finish_patch(&mut self, new: &Node, cx: &mut Cx, regroup: bool, replace_spans: bool) {
        self.node = new.clone();
        if regroup && new.is_textblock() {
            self.regroup_inline(cx);
        }
        self.has_view = self.slot.is_some() || self.children.iter().any(|c| c.has_view);
        if rinch_editor_core::tables::is_table(new)
            && (replace_spans
                || self
                    .children
                    .iter()
                    .flat_map(|row| &row.children)
                    .any(|cell| cell.grid_placement.is_none()))
        {
            self.sync_table_spans();
        }
        self.sync_trailing_break(cx.doc);
    }

    /// Reconcile this descriptor's children against `new`'s children.
    ///
    /// The children `new` shares with the old node by reference (`same_ref`) at
    /// the **start** and at the **end** are matched first and left alone; only
    /// the stretch between them is diffed, positionally: a child patched in
    /// place where it can be, replaced where its kind changed, new children
    /// inserted before the unchanged suffix, surplus ones discarded.
    ///
    /// Matching the suffix is what keeps a structural edit local (issue #905).
    /// A purely positional diff re-pointed every block after a split or join
    /// at its neighbour's host, rewriting each one's text — so one Enter in a
    /// long document re-shaped every paragraph below the caret on the desktop.
    /// A keyed/LIS pass is still not needed: an edit typically changes one contiguous
    /// stretch of siblings, which is exactly what prefix + suffix isolate.
    ///
    /// `content_start` is the position just inside `new`'s content (0 for the
    /// document), so each child's position is known for [`Self::update`].
    ///
    /// A changed stretch holding a node view is diffed by **node identity**
    /// instead ([`Self::diff_stretch_keyed`]): a view's node that only moved
    /// within the stretch (a block inserted before it and another removed after
    /// it in one transaction) keeps its mount rather than being matched by
    /// position against another node and remounted.
    ///
    /// A textblock's inline children are not placed in the host here: a new
    /// one is left unplaced and the answer says whether the structure changed
    /// (a child built, replaced — a changed mark set included — removed or
    /// moved), when the
    /// caller owes [`Self::regroup_inline`] (#1833). A text edit inside a run
    /// changes none of that.
    pub(super) fn diff_children(
        &mut self,
        new: &Node,
        cx: &mut Cx,
        content_start: usize,
        old_content_start: usize,
    ) -> bool {
        let plan = self.diff_plan(new, cx, content_start, old_content_start);
        if self.children[plan.start..plan.old_end]
            .iter()
            .any(|c| c.has_view)
        {
            self.diff_stretch_keyed(new, cx, &plan);
            return true;
        }
        let mut regroup = false;
        for i in plan.start..plan.start + plan.common() {
            if !self.children[i].update(new.child(i), cx, plan.new_at[i], plan.old_at[i]) {
                regroup = true;
                self.replace_child(i, new.child(i), cx);
            }
        }
        self.splice_rest(new, cx, &plan) || regroup
    }

    /// [`Self::diff_children`]'s plan: the positions, and the unchanged prefix
    /// and suffix.
    fn diff_plan(
        &self,
        new: &Node,
        cx: &Cx,
        content_start: usize,
        old_content_start: usize,
    ) -> DiffPlan {
        let new_count = new.child_count();
        let old_count = self.children.len();
        let mut old_at = Vec::with_capacity(old_count + 1);
        old_at.push(old_content_start);
        for c in &self.children {
            old_at.push(old_at[old_at.len() - 1] + c.node.node_size());
        }
        let mut new_at = Vec::with_capacity(new_count + 1);
        new_at.push(content_start);
        for i in 0..new_count {
            new_at.push(new_at[i] + new.child(i).node_size());
        }
        // Only a peer's change asks which copy is which, and only of a view's node.
        let twice = if cx.mapping.is_some() && self.children.iter().any(|c| c.has_view) {
            twice_keys(&self.children, new)
        } else {
            HashSet::new()
        };
        // A run matched by `same_ref` stops at a view's node that the model cannot
        // tell from another copy of it unless the remote mapping says it is this one
        // (`Cx::same_place`).
        let keeps = |i: usize, j: usize| {
            let old = &self.children[i];
            old.node.same_ref(new.child(j))
                && (!old.has_view
                    || cx.mapping.is_none()
                    || cx.same_place(
                        twice.contains(&node_key(&old.node)),
                        old_at[i],
                        old_at[i + 1],
                        new_at[j],
                    ))
        };
        let mut start = 0;
        while start < old_count && start < new_count && keeps(start, start) {
            start += 1;
        }
        let (mut old_end, mut new_end) = (old_count, new_count);
        while old_end > start && new_end > start && keeps(old_end - 1, new_end - 1) {
            old_end -= 1;
            new_end -= 1;
        }
        DiffPlan {
            start,
            old_end,
            new_end,
            old_at,
            new_at,
            twice,
        }
    }

    /// Kind changed — build a replacement for child `i` and swap it into the
    /// host (inside the old one's mark wrappers; `regroup_inline` moves it if
    /// its marks want others).
    fn replace_child(&mut self, i: usize, new_child: &Node, cx: &mut Cx) {
        let Some(replacement) = ViewDesc::build(new_child, cx) else {
            return;
        };
        // `replace_with` *detaches* the node it displaces (issue #719); the
        // `ViewDesc` holding it is overwritten here, so nothing can show it
        // again. `retire` says so, or the browser backend pins it for the life
        // of the page — this is a per-keystroke path.
        let old = std::mem::replace(&mut self.children[i], replacement);
        // A textblock's replacement is placed, and the old one retired, by
        // `regroup_inline`.
        if self.node.is_textblock() {
            self.deferred.push(old);
        } else {
            retire(old, cx, Some(&self.children[i].dom));
        }
    }

    /// The new children past the stretch patched in place are built, or the
    /// old ones past it dropped. Whether either happened.
    fn splice_rest(&mut self, new: &Node, cx: &mut Cx, plan: &DiffPlan) -> bool {
        let inline = self.node.is_textblock();
        let at = plan.start + plan.common();
        if plan.new_end > at {
            // New children go in before the unchanged suffix (or at the end).
            let anchor = if inline {
                None
            } else {
                self.block_end_anchor(plan.old_end)
            };
            let mut built = Vec::with_capacity(plan.new_end - at);
            for i in at..plan.new_end {
                if let Some(new_desc) = ViewDesc::build(new.child(i), cx) {
                    if inline {
                        built.push(new_desc);
                        continue;
                    }
                    // Before the unchanged suffix, or right after the last
                    // block: never after the overlays the view keeps in the
                    // root (`Self::block_end_anchor`).
                    match &anchor {
                        Some(next) => self.dom.insert_before(&new_desc.dom, next),
                        None => self.dom.append_child(&new_desc.dom),
                    }
                    built.push(new_desc);
                }
            }
            self.children.splice(at..at, built);
            true
        } else if plan.old_end > at {
            // Dropped for good — `discard`, not `remove` (issue #719).
            let extras: Vec<ViewDesc> = self.children.drain(at..plan.old_end).collect();
            for extra in extras {
                if inline {
                    self.deferred.push(extra);
                } else {
                    retire(extra, cx, None);
                }
            }
            true
        } else {
            false
        }
    }
}
