//! [`ViewDesc`] bookkeeping beside the tree walks of `tree.rs`: node-view
//! claims, node identity, retiring descriptors, regrouping inline content, and
//! the trailing-break placeholder.

use super::*;

impl Cx<'_> {
    /// Whether the old child at `old_pos` may be taken as the new child at `new_pos`
    /// when both are one `Rc` that stands more than once among the parent's old or
    /// new children (`ambiguous`), for a descriptor holding a view: only when the
    /// remote mapping carries it there untouched. Without a remote mapping, a local
    /// edit keeps the first match by `same_ref`, which is the pairing the collaboration
    /// projection makes for the same edit (its identity runs).
    pub(super) fn same_place(
        &self,
        ambiguous: bool,
        old_pos: usize,
        old_end: usize,
        new_pos: usize,
    ) -> bool {
        if !ambiguous {
            return true;
        }
        // REVIEW4: both ends, and the end checked for deletion (an insertion right
        // before the node sets `deleted_after` at its start).
        self.mapping.is_none_or(|m| {
            let s = m.map_result(old_pos, 1);
            let e = m.map_result(old_end, -1);
            s.pos == new_pos && e.pos == new_pos + (old_end - old_pos) && !e.deleted_before()
        })
    }
    /// Whether a registered spec draws `node`'s type: its descriptor needs a slot.
    pub(super) fn claims(&self, node: &Node) -> bool {
        self.views.is_some_and(|views| {
            !node.is_text() && node.is_leaf() && views.claims(node.type_name())
        })
    }

    /// A slot for `node`'s host `dom`, when a registered spec draws its type.
    pub(super) fn slot_for(&mut self, node: &Node, dom: &NodeHandle) -> Option<Rc<Slot>> {
        if !self.claims(node) {
            return None;
        }
        let slot = Slot::new(dom.clone(), self.doc.clone(), node.clone());
        self.work.push(Work::Sync(slot.clone()));
        self.slots.push(slot.clone());
        Some(slot)
    }
}

/// A node's identity as a number: the address of its shared allocation (its attrs
/// live in it), equal for two handles exactly when they are `same_ref`, while both
/// are alive.
pub(super) fn node_key(node: &Node) -> usize {
    std::ptr::from_ref(node.attrs()) as usize
}

/// The nodes ([`node_key`]) that stand more than once among `old` (a parent's
/// descriptors) or among `new`'s children: one `Rc` in two places (an in-editor
/// copy pasted beside its original), which `same_ref` cannot tell apart. One pass
/// over each list per child-list diff, so a remote change costs O(children), not
/// O(views × children) (the round-4 review of #1595, G2).
pub(super) fn twice_keys(old: &[ViewDesc], new: &Node) -> HashSet<usize> {
    let mut twice = HashSet::new();
    let mut seen = HashSet::new();
    for n in old.iter().map(|o| &o.node) {
        if !seen.insert(node_key(n)) {
            twice.insert(node_key(n));
        }
    }
    seen.clear();
    for j in 0..new.child_count() {
        let k = node_key(new.child(j));
        if !seen.insert(k) {
            twice.insert(k);
        }
    }
    twice
}

/// Take `desc`'s host out of the document for good, replacing it with
/// `replacement` when given. A subtree without node views is discarded at once
/// (issue #719); one with views is detached and its views marked removed, and the
/// discard waits for [`crate::node_views::run`] to dispose them first — their
/// cleanups run with no editor borrow held and still see their own nodes.
pub(super) fn retire(desc: ViewDesc, cx: &mut Cx, replacement: Option<&NodeHandle>) {
    if let Some(r) = replacement {
        desc.dom.replace_with(r);
    }
    if !desc.has_view {
        desc.dom.discard();
        return;
    }
    fn mark(desc: &ViewDesc, work: &mut Vec<Work>) {
        if let Some(slot) = &desc.slot {
            slot.mark_removed();
            work.push(Work::Sync(slot.clone()));
        }
        for c in &desc.children {
            if c.has_view {
                mark(c, work);
            }
        }
    }
    mark(&desc, cx.work);
    if replacement.is_none() {
        desc.dom.remove();
    }
    cx.work.push(Work::Discard(desc.dom));
}

impl ViewDesc {
    /// Place this textblock's inline children in their mark wrappers (#1833).
    ///
    /// Walking the children left to right with a stack of open wrappers
    /// (outermost first), a child keeps every open wrapper, from the outside
    /// in, whose mark it also carries, closes the rest, and opens its other
    /// marks inside them, the last in canonical (type-name) order outermost
    /// — the nesting a run alone always had. So a mark that continues from
    /// one run into the next is one element (inline code split by bold is
    /// one `<code>`, one pill), where each run used to have a wrapper chain of
    /// its own; a run's nesting therefore depends on the runs before it, and
    /// can differ from the copy-out HTML's, which nests each run alone.
    ///
    /// A run whose mark set changed has been rebuilt by the diff
    /// ([`Self::update`] refuses it), so its new node arrives detached. A
    /// wrapper is reused, for the same mark, from the child's own previous
    /// chain before one is made; a wrapper this pass makes is filled while
    /// still detached and then attached; a node already in place is not
    /// touched ([`place_children`]); the children the diff dropped are retired
    /// once their successors are in place ([`Self::deferred`]); and a wrapper
    /// no child uses any more is discarded. Run only when the children's
    /// structure changed ([`Self::diff_children`]): a text edit inside a run
    /// costs nothing here. The root runs it too when the schema's top node is
    /// a textblock.
    pub(super) fn regroup_inline(&mut self, cx: &mut Cx) {
        let doc = cx.doc;
        // (container, the nodes it holds); index 0 is the textblock itself.
        let mut containers: Vec<(NodeHandle, Vec<NodeHandle>)> =
            vec![(self.dom.clone(), Vec::with_capacity(self.children.len()))];
        // The open wrappers, outermost first: (mark, host, container index).
        let mut stack: Vec<(Mark, NodeHandle, usize)> = Vec::new();
        let mut used: HashSet<u64> = HashSet::new();
        let mut reused_ids: HashSet<u64> = HashSet::new();
        for child in &mut self.children {
            let marks: Vec<&Mark> = child
                .node
                .marks()
                .iter()
                .filter(|m| mark_dom_tag(m).is_some())
                .collect();
            let keep = stack
                .iter()
                .take_while(|(m, _, _)| marks.contains(&m))
                .count();
            stack.truncate(keep);
            for &mark in marks.iter().rev() {
                if stack.iter().any(|(m, _, _)| m == mark) {
                    continue;
                }
                let reused = child
                    .wraps
                    .iter()
                    .find(|(m, w)| m == mark && !used.contains(&w.node_id().0))
                    .map(|(_, w)| w.clone());
                if let Some(w) = &reused {
                    reused_ids.insert(w.node_id().0);
                }
                let Some(wrapper) = reused.or_else(|| {
                    let el = create_element(doc, &mark_dom_tag(mark)?)?;
                    apply_mark_attrs(&el, mark);
                    Some(el)
                }) else {
                    continue;
                };
                used.insert(wrapper.node_id().0);
                let parent = stack.last().map_or(0, |(_, _, c)| *c);
                containers[parent].1.push(wrapper.clone());
                containers.push((wrapper.clone(), Vec::new()));
                stack.push((mark.clone(), wrapper, containers.len() - 1));
            }
            let parent = stack.last().map_or(0, |(_, _, c)| *c);
            containers[parent].1.push(child.dom.clone());
            child.wraps = stack
                .iter()
                .map(|(m, w, _)| (m.clone(), w.clone()))
                .collect();
        }
        if let Some(br) = &self.trailing_break {
            containers[0].1.push(br.clone());
        }
        let reused = reused_ids;
        // A wrapper made by this pass is filled first, innermost first, while
        // it is detached: building it costs the host's layout nothing. Then the
        // rest top-down: a container is in its final place before its own
        // nodes go in, so no node is ever put inside one of its descendants
        // (a made wrapper is empty but for what this pass put in it).
        for (host, want) in containers.iter().skip(1).rev() {
            if !reused.contains(&host.node_id().0) {
                place_children(host, want);
            }
        }
        for (i, (host, want)) in containers.iter().enumerate() {
            if i == 0 || reused.contains(&host.node_id().0) {
                place_children(host, want);
            }
        }
        // The dropped children go now: their successors are in place, and
        // the wrappers they sat in are still standing (a node view's host is
        // detached by `retire` before its wrapper is discarded below).
        for old in std::mem::take(&mut self.deferred) {
            retire(old, cx, None);
        }
        let stale: Vec<NodeHandle> = std::mem::take(&mut self.inline_wrappers)
            .into_iter()
            .filter(|w| !used.contains(&w.node_id().0))
            .collect();
        // Detach them all first: one may be inside another, and each is
        // discarded on its own (issue #719 — gone for good).
        for w in &stale {
            w.remove();
        }
        for w in stale {
            w.discard();
        }
        self.inline_wrappers = containers.into_iter().skip(1).map(|(w, _)| w).collect();
    }

    /// Show or drop the **trailing-break placeholder**: a `<br
    /// data-pm-trailing-break>` after a textblock whose last child is a hard
    /// break or text ending in a newline, which is ProseMirror's rule for its
    /// `ProseMirror-trailingBreak`.
    ///
    /// A line box after a block's last forced break exists in CSS only when
    /// something comes after the break: `<p>a<br></p>` and a code block's
    /// `<pre>a\n</pre>` are one line, in every browser and on rinch-dom
    /// (#1172). So a paragraph ending in a hard break (Shift+Enter at its end),
    /// or a code block whose text ends in a newline (a load, a peer's edit),
    /// would show no line for the caret after the break to sit on. The second
    /// `<br>` is that something; the line it ends is the empty one.
    ///
    /// It is outside the model, after every model position, and outside the
    /// descriptors (`children` stays 1:1 with the node's): it carries no
    /// `data-pm-type`, so the web's DOM-point and mirror walks count nothing for
    /// it, and it is after the textblock's last position, so the caret map
    /// never reaches its byte — past the model's end, [`ifc_byte_to_char`]
    /// answers the block's end.
    pub(super) fn sync_trailing_break(&mut self, doc: &DocRef) {
        let last = (!self.is_text && self.node.is_textblock() && self.node.child_count() > 0)
            .then(|| self.node.child(self.node.child_count() - 1));
        let wanted = last.is_some_and(|last| match last.text() {
            Some(text) => text.ends_with('\n'),
            None => node_dom_tag(last) == "br",
        });
        match (wanted, self.trailing_break.is_some()) {
            (true, false) => {
                if let Some(br) = create_element(doc, "br") {
                    br.set_attribute(TRAILING_BREAK_ATTR, "");
                    self.dom.append_child(&br);
                    self.trailing_break = Some(br);
                }
            }
            (false, true) => {
                // Gone for good — `discard`, not `remove` (issue #719).
                if let Some(br) = self.trailing_break.take() {
                    br.discard();
                }
            }
            _ => {}
        }
    }

    /// The host node a block child that is to follow `children[..end]` is
    /// inserted before: the first child of the unchanged suffix, else the
    /// trailing-break placeholder, else whatever host node follows
    /// `children[end - 1]` (with no children, the host's first node after the
    /// empty-editor placeholder, which leads the root and stays before the
    /// first block it overlays).
    ///
    /// The root also holds nodes that are not blocks: the caret, the selection
    /// rectangles, the node-selection outline, the drop caret, the IME preedit,
    /// all appended after the blocks. A block appended at the very end goes in
    /// before them, so the host's children start with the blocks, in the
    /// model's order, and sibling selectors over the blocks (`p + p`,
    /// `:last-child`) read the document rather than wherever the caret is.
    /// `None` means the blocks end the host and the new one is appended.
    pub(super) fn block_end_anchor(&self, end: usize) -> Option<NodeHandle> {
        if let Some(next) = self.children.get(end) {
            return Some(next.dom.clone());
        }
        if let Some(br) = &self.trailing_break {
            return Some(br.clone());
        }
        match end.checked_sub(1).and_then(|i| self.children.get(i)) {
            Some(last) => last.dom.next_sibling(),
            None => match self.dom.children().into_iter().next() {
                Some(first) if first.get_attribute(PLACEHOLDER_ATTR).is_some() => {
                    first.next_sibling()
                }
                first => first,
            },
        }
    }

    /// The placed host node of the first block child, if any (the placeholder is
    /// inserted before it so it overlays the empty editor).
    pub(super) fn first_child_dom(&self) -> Option<&NodeHandle> {
        self.children.first().map(|c| &c.dom)
    }
}
