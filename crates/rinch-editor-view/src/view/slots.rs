//! Node-view slots: the node views mounted in the view, where they are, and
//! their hosts.

use super::*;

impl RinchDomEditorView {
    /// The editor container (the `doc` node's element).
    pub(crate) fn container(&self) -> &NodeHandle {
        &self.root.dom
    }

    /// The node-view work queued since the last call ([`crate::node_views::run`]).
    pub(crate) fn take_node_view_work(&mut self) -> Vec<Work> {
        std::mem::take(&mut self.node_view_work)
    }

    /// Prove, for the next [`EditorView::update_dom`], which nodes are the same
    /// node with other attributes: positions in the new document ([`Cx::kept`]).
    pub(crate) fn set_kept(&mut self, kept: Vec<Kept>) {
        self.kept = kept;
    }

    /// For the next [`EditorView::update_dom`], which applies a **peer's** change:
    /// that transaction's mapping ([`Cx::mapping`]).
    #[cfg(feature = "collaboration")]
    pub(crate) fn set_remote_mapping(&mut self, mapping: Mapping) {
        self.remote_mapping = Some(mapping);
    }

    /// Re-read which nodes the registered specs draw (a spec was registered or
    /// released): a node of a newly drawn type gets a slot, and every slot is
    /// matched again.
    pub(crate) fn rescan_node_views(&mut self) {
        if self.node_views_off {
            return;
        }
        let registry = self.node_views.clone();
        fn walk(desc: &mut ViewDesc, cx: &mut Cx) {
            match &desc.slot {
                Some(slot) => cx.work.push(Work::Sync(slot.clone())),
                None if !desc.is_text => desc.slot = cx.slot_for(&desc.node, &desc.dom),
                None => {}
            }
            for c in &mut desc.children {
                walk(c, cx);
            }
            desc.has_view = desc.slot.is_some() || desc.children.iter().any(|c| c.has_view);
        }
        let mut cx = Cx {
            doc: &self.doc,
            views: Some(&*registry),
            kept: &[],
            mapping: None,
            work: &mut self.node_view_work,
            slots: &mut self.slots,
        };
        for c in &mut self.root.children {
            walk(c, &mut cx);
        }
        self.root.has_view = self.root.children.iter().any(|c| c.has_view);
        let selected = self.selected_slot.clone();
        if let Some(slot) = selected {
            self.node_view_work.push(Work::Sync(slot));
        }
    }

    /// Queue a refresh of every view's read-only and dark-mode memos.
    pub(crate) fn node_view_flags_changed(&mut self) {
        if !self.slots.is_empty() {
            self.node_view_work.push(Work::Flags(self.slots.clone()));
        }
    }

    /// The editor is unmounting: hand back every slot for disposal, and make no
    /// more.
    pub(crate) fn dispose_node_views(&mut self) -> Vec<Rc<Slot>> {
        self.node_views_off = true;
        self.selected_slot = None;
        self.node_view_work.clear();
        std::mem::take(&mut self.slots)
    }

    /// The model position just before the node `slot` is for.
    pub(crate) fn slot_pos(&self, slot: &Rc<Slot>) -> Option<usize> {
        fn walk(desc: &ViewDesc, slot: &Rc<Slot>, content_start: usize) -> Option<usize> {
            let mut pos = content_start;
            for child in &desc.children {
                if child.slot.as_ref().is_some_and(|s| Rc::ptr_eq(s, slot)) {
                    return Some(pos);
                }
                if child.has_view
                    && let Some(found) = walk(child, slot, pos + 1)
                {
                    return Some(found);
                }
                pos += child.node.node_size();
            }
            None
        }
        walk(&self.root, slot, 0)
    }

    /// Swap the host element of the inline leaf `slot` is for: for an inline-block
    /// `<span>` a node view is mounted in (`view_host`), or back for the node's own
    /// element (an `<img>`). The descriptor, any mark wrapper around it and the
    /// slot all name the new element; the old one is discarded. `false` when the
    /// slot is not in this view or the document is gone.
    pub(crate) fn swap_inline_host(&mut self, slot: &Rc<Slot>, view_host: bool) -> bool {
        fn find<'a>(desc: &'a mut ViewDesc, slot: &Rc<Slot>) -> Option<&'a mut ViewDesc> {
            if desc.slot.as_ref().is_some_and(|s| Rc::ptr_eq(s, slot)) {
                return Some(desc);
            }
            if !desc.has_view {
                return None;
            }
            desc.children.iter_mut().find_map(|c| find(c, slot))
        }
        let doc = self.doc.clone();
        let Some(desc) = find(&mut self.root, slot) else {
            return false;
        };
        let tag = if view_host {
            "span".to_string()
        } else {
            node_dom_tag(&desc.node)
        };
        let Some(el) = create_element(&doc, &tag) else {
            return false;
        };
        if view_host {
            apply_view_host_attrs(&el, &desc.node, None);
        } else {
            apply_element_attrs(&el, &desc.node, None);
        }
        desc.host_classes.move_to(&el);
        let old = desc.dom.clone();
        // In place: its mark wrappers (`<a>`) stay around it.
        old.replace_with(&el);
        desc.dom = el.clone();
        old.discard();
        slot.set_host(el, view_host);
        // The box the caret and the node outline are drawn from moved.
        self.view_boxes.clear();
        true
    }

    /// The slot of the node starting at `pos`, if it has one.
    pub(crate) fn slot_at(&self, doc: &Node, pos: Pos) -> Option<Rc<Slot>> {
        let r = doc.resolve(pos).ok()?;
        let mut desc = &self.root;
        for d in 0..r.depth() {
            desc = desc.children.get(r.index(d))?;
        }
        desc.children.get(r.index(r.depth()))?.slot.clone()
    }

    /// The slot whose host is the element `host_id`.
    pub(crate) fn slot_by_host(&self, host_id: u64) -> Option<Rc<Slot>> {
        self.slots
            .iter()
            .find(|s| s.host().node_id().0 == host_id)
            .cloned()
    }

    /// Whether `pos` names a node with a mounted view.
    pub(crate) fn has_mounted_view_at(&self, doc: &Node, pos: Pos) -> bool {
        self.slot_at(doc, pos).is_some_and(|s| s.is_mounted())
    }

    /// Follow the selection onto the node-view slot it node-selects.
    pub(super) fn sync_selected_slot(&mut self, state: &EditorState) {
        if self.slots.is_empty() && self.selected_slot.is_none() {
            return;
        }
        let now = match &state.selection {
            Selection::Node(n) => self.slot_at(&state.doc, n.anchor),
            _ => None,
        };
        let same = match (&now, &self.selected_slot) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some(old) = self.selected_slot.take()
            && old.set_selected(false)
        {
            self.node_view_work.push(Work::Flags(vec![old]));
        }
        if let Some(new) = &now
            && new.set_selected(true)
        {
            self.node_view_work.push(Work::Flags(vec![new.clone()]));
        }
        self.selected_slot = now;
    }

    /// Whether a mounted view's host box changed since the last call.
    pub(super) fn node_view_hosts_moved(&mut self) -> bool {
        if self.view_boxes.is_empty() && !self.slots.iter().any(|s| s.is_mounted()) {
            return false;
        }
        let Some(doc) = self.doc.upgrade() else {
            return false;
        };
        let boxes: Vec<(u64, (i32, i32, i32, i32))> = {
            let d = doc.borrow();
            self.slots
                .iter()
                .filter(|s| s.is_mounted())
                .filter_map(|s| {
                    let id = s.host().node_id().0;
                    let (x, y, w, h) = d.query_node_layout(id)?;
                    Some((
                        id,
                        (
                            x.round() as i32,
                            y.round() as i32,
                            w.round() as i32,
                            h.round() as i32,
                        ),
                    ))
                })
                .collect()
        };
        let moved = boxes != self.view_boxes;
        self.view_boxes = boxes;
        moved
    }
}
