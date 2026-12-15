//! Label activation (issue #866): a press on a `<label>` activates the control
//! it labels, as a browser's does.

use super::*;

impl RinchApp {
    // ── Label activation (issue #866) ────────────────────────────────────

    /// The `<label>` a press on `hit` activates, if any: the nearest `<label>`
    /// ancestor-or-self, unless the walk meets **interactive content** first —
    /// a press on a `<button>`, a link or the control itself inside a label is
    /// that element's alone, as in Chrome (whose label handler returns for a
    /// target inside interactive content). A `<label>` is interactive content
    /// too, so of nested labels only the innermost acts.
    pub(super) fn pressed_label(tree: &rinch_dom::NodeTree, hit: u64) -> Option<u64> {
        let mut cur = Some(hit);
        while let Some(nid) = cur {
            let node = tree.get(nid)?;
            if node.tag() == Some("label") {
                return Some(nid);
            }
            if Self::is_interactive_content(node) {
                return None;
            }
            // The box tree, as the claim walks above: an anonymous box a press
            // can land on is not in the element tree (#566).
            cur = rinch_dom::RinchDocument::box_tree_parent(&tree.nodes, nid);
        }
        None
    }

    /// HTML's *interactive content* (minus `<label>`, which
    /// [`Self::pressed_label`] tests first): what a press inside a label keeps
    /// for itself. A `tabindex` does not make an element interactive content —
    /// Chrome 156 forwards a press on a `<span tabindex>` inside a label.
    fn is_interactive_content(node: &rinch_dom::Node) -> bool {
        let has = |attr: &str| node.attributes().contains_key(attr);
        match node.tag() {
            Some("button" | "details" | "embed" | "iframe" | "select" | "textarea") => true,
            Some("a") => has("href"),
            Some("audio" | "video") => has("controls"),
            Some("img") => has("usemap"),
            Some("input") => !Self::input_is_hidden(node),
            _ => false,
        }
    }

    fn input_is_hidden(node: &rinch_dom::Node) -> bool {
        node.attributes()
            .get("type")
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("hidden"))
    }

    /// HTML's *labelable elements*: what a label can label.
    fn is_labelable(node: &rinch_dom::Node) -> bool {
        match node.tag() {
            Some("button" | "meter" | "output" | "progress" | "select" | "textarea") => true,
            Some("input") => !Self::input_is_hidden(node),
            _ => false,
        }
    }

    /// A label's **labeled control** (HTML's `label.control`): with a `for`
    /// attribute, the first element in tree order in the label's tree with
    /// that `id`, if it is labelable — a `for` that names nothing labelable
    /// labels nothing, it does not fall back to a descendant; without one, the
    /// label's first labelable descendant in tree order.
    pub(super) fn labeled_control(tree: &rinch_dom::NodeTree, label: u64) -> Option<u64> {
        let node = tree.get(label)?;
        if let Some(for_id) = node.attributes().get("for") {
            let mut root = label;
            while let Some(parent) = tree.get(root).and_then(|n| n.parent) {
                root = parent;
            }
            let target = Self::first_in_tree_order(tree, root, &|n| {
                n.attributes().get("id").is_some_and(|id| id == for_id)
            })?;
            return tree
                .get(target)
                .is_some_and(Self::is_labelable)
                .then_some(target);
        }
        node.children
            .iter()
            .find_map(|&child| Self::first_in_tree_order(tree, child, &Self::is_labelable))
    }

    /// The first node of the subtree at `root` (itself included), in tree
    /// order, that `pred` accepts.
    fn first_in_tree_order(
        tree: &rinch_dom::NodeTree,
        root: u64,
        pred: &dyn Fn(&rinch_dom::Node) -> bool,
    ) -> Option<u64> {
        let mut stack = vec![root];
        while let Some(nid) = stack.pop() {
            // `root` and every id below it come from a walk of the tree.
            let Some(node) = tree.get_live(nid) else {
                continue;
            };
            if node.tag().is_some() && pred(node) {
                return Some(nid);
            }
            stack.extend(node.children.iter().rev().copied());
        }
        None
    }

    /// A label's activation behaviour, after the press's own click (issue
    /// #866): focus the label's control, then click it — the nearest live
    /// `data-rid` above the control, which is what a press on the control
    /// itself dispatches. Chrome 156's order for a press on a label is
    /// `click@label | focus@control | click@control`.
    ///
    /// Skipped when the label or its control changed under the press's own
    /// handler (re-checked on the tree as it is now; Chrome resolves the
    /// control after the label's listeners, and a label the handler replaced
    /// has nothing of rinch's left to forward to), and when the control is
    /// disabled — by its own `disabled` or a disabled `<fieldset>` — which
    /// Chrome neither focuses nor clicks.
    ///
    /// The control's `data-rid` is **not** dispatched again when it is the one
    /// the press already dispatched (`dispatched`): `Checkbox`, `Radio` and
    /// `Switch` put their handler on the `<label>` around the `<input>`, and a
    /// browser's second click there is the gesture duplicate rinch-web
    /// suppresses (#272). One press, one toggle.
    pub(super) fn activate_label_control(
        &mut self,
        label: u64,
        control: u64,
        dispatched: Option<u64>,
        point: (f32, f32),
        viewport: (f32, f32),
    ) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        let rid = {
            let d = doc.borrow();
            let still_labels =
                rinch_core::dom::DomTree::is_connected(&*d, rinch_core::dom::NodeId(label))
                    && d.tree.get(label).and_then(|n| n.tag()) == Some("label")
                    && Self::labeled_control(&d.tree, label) == Some(control);
            if !still_labels || Self::node_is_disabled_in_tree(&d.tree, control) {
                return;
            }
            let mut rid = None;
            let mut cur = Some(control);
            while let Some(nid) = cur {
                let Some(node) = d.tree.get(nid) else { break };
                if let Some(handler_id) = node
                    .attributes()
                    .get("data-rid")
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&h| events::has_click_handler(events::EventHandlerId(h)))
                {
                    rid = Some((nid, handler_id));
                    break;
                }
                cur = node.parent;
            }
            rid
        };
        self.try_focus_input(control);
        // A press on a label that focused its text field (#2862).
        if self.focus_target == FocusTarget::Input(control) {
            self.spell_user_focus(control);
        }
        if let Some((node_id, handler_id)) = rid
            && dispatched != Some(node_id)
        {
            self.dispatch_rid_click(
                node_id,
                handler_id,
                events::TextHitInfo::default(),
                point,
                MouseButton::Left,
                viewport,
                None,
            );
        }
    }
}
