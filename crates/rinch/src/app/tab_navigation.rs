//! Tab and Shift+Tab: the sequential focus order, `trap_focus` roots, and
//! the walk that collects the Tab stops.

use super::*;

/// What [`RinchApp::collect_tab_stops_from`] found under a root.
pub(super) struct TabStops {
    /// Every Tab stop, in tree order, with the `tabindex` it behaves as.
    pub(super) stops: Vec<(u64, i32)>,
    /// How many of `stops` precede the probe in tree order, when the probe was
    /// inside the root.
    pub(super) probe_rank: Option<usize>,
}

impl RinchApp {
    // ── Tab navigation ─────────────────────────────────────────────────

    /// Handle Tab/Shift+Tab key to navigate between focusable elements.
    ///
    /// Answers whether Tab was used (`RinchApp::key_down_unused`, #3062): it
    /// moved the focus, or an open `trap_focus` overlay kept it. With no trap
    /// and nothing focusable in the document, Tab is unused.
    pub(super) fn handle_tab(&mut self, shift: bool) -> bool {
        // Find current focused element: a focused input, a generic focusable
        // node held by the arbiter, or — falling back — the DOM's focused node
        // or, with nothing focused, the element last pressed
        // (`Interaction::tab_start`, Chrome's starting point), resolved upward
        // to its nearest focusable ancestor.
        let current = match self.focus_target {
            // The arbiter is the source of truth; `focused_input_node_id` only
            // ever accompanies `Input` (kept as a fallback so a broken
            // invariant degrades to the same answer rather than anchoring Tab
            // on a stale input).
            FocusTarget::Input(id) | FocusTarget::Node(id) => Some(id),
            // An editor starts Tab from its container. An editable one is a
            // stop by default (#3470, as a Chrome `contenteditable`); a
            // read-only one lets Tab go (#833) and is a stop only if the app
            // gave it a `tabindex`, otherwise placed in tree order like any
            // non-stop start.
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => Some(id),
            _ => self.focused_input_node_id,
        };

        // `trap_focus` (issue #474): an open overlay confines Tab to itself, by
        // being the root the collection walks from. `handle_tab` wraps modulo
        // the list it is handed and knows nothing else, so containment costs
        // one substitution here and no change to the cycling below. Resolved
        // *after* `current`, because the trap chosen is the one the current
        // claim sits inside.
        // The node Tab starts from when it is not itself a Tab stop (a clicked
        // `tabindex="-1"` node, a plain element): the arbiter's claim, else
        // the DOM's focus or the last press.
        let probe =
            current.or_else(|| Self::unclaimed_tab_start(&self.doc.as_ref()?.borrow().tree));
        let trap = self.tab_trap_root(current);
        let TabStops { stops, probe_rank } = self.collect_tab_stops_from(trap.unwrap_or(0), probe);
        // A trap with nothing focusable inside it swallows Tab rather than
        // letting it out: that is what containment means, and it is the state a
        // browser leaves an `inert`-ed page in too.
        if stops.is_empty() {
            return trap.is_some();
        }
        // The sequence (issue #435): positive `tabindex` ascending, then `0`,
        // ties in tree order — a stable sort of the tree-ordered stops. The
        // focusable set stays tree-ordered in `stops`, because a start that is
        // not in the sequence resumes at its *tree* neighbour below.
        let sequence = Self::tab_sequence(&stops);
        let seq_pos = |node: u64| sequence.iter().position(|&n| n == node);

        let current_idx = current.and_then(seq_pos).or_else(|| {
            // A start the walk visited is not a stop, and resumes at its tree
            // neighbour below — also when it sits *inside* a stop, where Chrome
            // does not anchor on the enclosing stop (`D[2]{F[-1]} A E[2]`: Tab
            // from F is A, not E). The ancestor walk is for a claim the walk
            // could not place at all.
            if probe_rank.is_some() {
                return None;
            }
            let doc = self.doc.as_ref()?;
            let d = doc.borrow();
            let mut cur = Self::unclaimed_tab_start(&d.tree);
            while let Some(id) = cur {
                if let Some(idx) = seq_pos(id) {
                    return Some(idx);
                }
                cur = d.tree.get(id).and_then(|n| n.parent);
            }
            None
        });

        let n = sequence.len();
        let target_idx = match (current_idx, shift) {
            (Some(idx), false) => (idx + 1) % n,
            (Some(idx), true) => idx.checked_sub(1).unwrap_or(n - 1),
            // A start inside `root` that is not a Tab stop goes to the next
            // stop after it in TREE order, whatever that stop's tabindex, and
            // Shift+Tab to the previous one; the sequence continues from there.
            // With nothing after it, Tab goes to the first stop at `0` (not the
            // sequence's first) and Shift+Tab with nothing before it wraps to
            // the last — all as measured in Chrome 153 (`tab_order_tests`).
            (None, false) => match probe_rank {
                Some(r) if r < stops.len() => seq_pos(stops[r].0).unwrap_or(0),
                Some(_) => sequence
                    .iter()
                    .position(|&id| stops.iter().any(|&(s, t)| s == id && t <= 0))
                    .unwrap_or(0),
                None => 0,
            },
            (None, true) => match probe_rank {
                Some(r) if r > 0 => seq_pos(stops[r - 1].0).unwrap_or(n - 1),
                _ => n - 1,
            },
        };

        let target = sequence[target_idx];
        self.focus_element(target);
        // The user moved the focus by the keyboard (#3440).
        self.note_keyboard_focus(target);
        // A Tab onto a text field or an editor is the user's interaction
        // (#2862).
        if self.focus_target == FocusTarget::Input(target) {
            self.spell_user_focus(target);
        }
        #[cfg(feature = "windowing")]
        if self.focus_target == FocusTarget::Editor(target)
            && let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), target)
        {
            handle.spell_user_focus();
        }
        true
    }

    /// Where Tab starts when the arbiter names no node: the DOM's focused node,
    /// else the element last pressed.
    fn unclaimed_tab_start(tree: &rinch_dom::NodeTree) -> Option<u64> {
        tree.interaction.focused_node.or(tree.interaction.tab_start)
    }

    /// The Tab sequence over tree-ordered `stops` (issue #435): every positive
    /// `tabindex` in ascending order, then every `0`, ties in tree order — the
    /// HTML sequential focus navigation order. A stable sort, so tree order is
    /// what breaks ties.
    pub(super) fn tab_sequence(stops: &[(u64, i32)]) -> Vec<u64> {
        let mut seq: Vec<(u64, i32)> = stops.to_vec();
        seq.sort_by_key(|&(_, t)| if t > 0 { (0u8, t) } else { (1u8, 0) });
        seq.into_iter().map(|(id, _)| id).collect()
    }

    /// The live focus trap Tab is confined to, if any (issue #474).
    ///
    /// Two rules, in order:
    ///
    /// 1. **The nearest visible trap the current claim sits inside.** Whatever
    ///    holds the keyboard keeps it.
    /// 2. **Otherwise, the last visible trap in DOM pre-order.** Nothing is
    ///    focused, or focus is outside every trap (an overlay that has just
    ///    opened, before anything inside it is focused). Last, not first, is
    ///    the nesting rule: an overlay opened from inside another is rendered
    ///    deeper, so later.
    ///
    /// **The two rules agree about nesting, and that is worth knowing before
    /// touching either.** For a trap inside a trap the inner one is *both* the
    /// nearest ancestor of a claim inside it and the last in pre-order, so rule
    /// 2 alone answers "the inner wins while it is open" and "the outer takes
    /// over when it closes" — measured, by deleting rule 1 and watching the
    /// nesting fixtures stay green. Rule 1 earns its place on **siblings**:
    /// two traps open at once where neither contains the other (a `Drawer` and
    /// a `Popover` elsewhere on the page), where rule 2 would drag Tab out of
    /// the one the user is typing in and into the later one.
    /// `trap_focus_tests::focus_inside_one_of_two_sibling_traps_stays_in_that_one`
    /// is the sole witness; delete it and rule 1 has no test at all.
    ///
    /// **`z-index` is deliberately not consulted**, so a raised-but-earlier
    /// overlay loses to a later one. That matches the Escape dismiss stack,
    /// which is LIFO by registration for the same reason, and it means one
    /// mental model covers both keys.
    ///
    /// Visibility is checked at every step, so a *closed* overlay is skipped
    /// even if it kept the attribute — see [`Self::node_is_visible`].
    pub(super) fn tab_trap_root(&self, current: Option<u64>) -> Option<u64> {
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();

        // 1. Ancestor-or-self of whatever holds focus. The DOM's own focused
        //    node is the fallback for a claim the arbiter does not model as a
        //    node id (a `Select` popup, the editor), and the element last
        //    pressed the one for no claim at all.
        let mut cur = current.or_else(|| Self::unclaimed_tab_start(&d.tree));
        while let Some(id) = cur {
            let Some(node) = d.tree.get(id) else { break };
            if Self::node_traps_focus(node) && Self::node_is_visible(node) {
                return Some(id);
            }
            cur = node.parent;
        }

        // 2. The last one in pre-order. The walk pushes children in reverse so
        //    the stack pops them in document order, which is what makes "last"
        //    mean last in the document rather than last visited.
        let mut last = None;
        let mut stack = vec![0u64];
        while let Some(nid) = stack.pop() {
            let Some(node) = d.tree.get(nid) else {
                continue;
            };
            if Self::node_traps_focus(node) && Self::node_is_visible(node) {
                last = Some(nid);
            }
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        last
    }

    /// Collect all focusable node IDs in DOM pre-order.
    ///
    /// **Tree order, not Tab order** — `handle_tab` sorts positive `tabindex`
    /// first itself ([`Self::tab_sequence`], issue #435). Tests only: the
    /// runtime walks through [`Self::collect_tab_stops_from`].
    #[cfg(test)]
    pub(super) fn collect_focusable_nodes(&self) -> Vec<u64> {
        self.collect_focusable_nodes_from(0)
    }

    /// The same collection, confined to the subtree at `root`, in tree order.
    ///
    /// `root = 0` is the whole document, which is what
    /// `Self::collect_focusable_nodes` asks for. Any other root is a focus
    /// trap (issue #474) — and because `handle_tab` wraps modulo the list it is
    /// given, confining the list is the whole of confining Tab. Tree order is
    /// also what [`Self::focus_into_subtree`] needs: HTML picks a dialog's
    /// focus delegate in tree order, not in Tab order.
    pub(super) fn collect_focusable_nodes_from(&self, root: u64) -> Vec<u64> {
        self.collect_tab_stops_from(root, None)
            .stops
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    /// The walk behind [`Self::collect_focusable_nodes_from`]: every Tab stop
    /// under `root` in tree order with the `tabindex` it behaves as (`0` for a
    /// `data-oninput` control with none), plus — when `probe` is inside `root`
    /// — how many stops precede it in tree order, which is where a Tab from a
    /// node that is not itself a stop resumes.
    pub(super) fn collect_tab_stops_from(&self, root: u64, probe: Option<u64>) -> TabStops {
        let Some(doc) = &self.doc else {
            return TabStops {
                stops: Vec::new(),
                probe_rank: None,
            };
        };
        let d = doc.borrow();
        let mut result = Vec::new();
        let mut out_probe_rank = None;

        // Walk DOM tree depth-first from `root`. The flag rides the stack
        // because `<fieldset disabled>` is the one element whose `disabled`
        // reaches into its subtree (its form controls), and inheriting it downwards costs nothing
        // where an ancestor walk per node would be quadratic. It is seeded from
        // *above* `root`, which is a no-op for the whole-document walk and the
        // only way a trap inside a disabled fieldset stays disabled.
        let mut stack: Vec<(u64, bool)> = vec![(root, Self::inherited_disable_above(&d, root))];
        while let Some((nid, inherited_disabled)) = stack.pop() {
            let Some(node) = d.tree.get(nid) else {
                continue;
            };
            if probe == Some(nid) {
                out_probe_rank = Some(result.len());
            }

            // A disabled or negative-tabindex node is not itself focusable, but
            // its children still are (web semantics remove only the node from
            // the Tab order, not its subtree — `<fieldset>` above is the sole
            // exception, for the form controls in it). Same for zero-size or `visibility: hidden`
            // (invisible, unclickable) nodes. The tabindex test parses like the
            // focusable test below so `-2`, `-01`, … are negative too, not just
            // the literal string "-1".
            // A disabled fieldset reaches only the form controls in it
            // (`rinch_dom::node_is_disabled_in_tree`, #3771): a link or a
            // `tabindex` element there is still a stop, as in Chrome.
            let self_disabled = Self::node_is_disabled(node);
            let skip_self = self_disabled
                || inherited_disabled && rinch_dom::tag_is_disableable(node.tag())
                || Self::effective_tabindex(node).is_some_and(|v| v < 0)
                || !Self::node_is_visible(node);

            if !skip_self {
                // Focusable: an effective `tabindex >= 0` — explicit, or
                // implied by the tag (issue #252) — or a custom control that
                // takes text input without one.
                let has_oninput = node.attributes().contains_key("data-oninput");
                // An editable rich-text editor is a stop at `0` with no
                // `tabindex`, as a Chrome `contenteditable` is (#3470).
                let tabindex = Self::effective_tabindex(node)
                    .filter(|&v| v >= 0)
                    .or_else(|| Self::implied_editor_tabindex(d.doc_key(), nid, node));

                if has_oninput || tabindex.is_some() {
                    result.push((nid, tabindex.unwrap_or(0)));
                }
            }

            // A disabled `<fieldset>` disables its descendant form controls —
            // except those inside its first `<legend>`, which HTML keeps enabled so a form
            // can put the control that re-enables the section there.
            let is_disabling_fieldset = self_disabled && node.tag() == Some("fieldset");
            let disables_subtree = inherited_disabled || is_disabling_fieldset;
            // Only *this* fieldset's legend is exempt from *this* fieldset. An
            // outer disabled fieldset still reaches in, so an already-inherited
            // disable is not undone by a nested legend.
            let legend_exempt = (is_disabling_fieldset && !inherited_disabled)
                .then(|| rinch_dom::first_legend_child(&d.tree, node))
                .flatten();

            // Push children in reverse order so first child is processed first
            for &child_id in node.children.iter().rev() {
                stack.push((
                    child_id,
                    disables_subtree && Some(child_id) != legend_exempt,
                ));
            }
        }

        TabStops {
            stops: result,
            probe_rank: out_probe_rank,
        }
    }
}
