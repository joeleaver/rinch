//! Which nodes can take focus: disabled and read-only state, `tabindex`,
//! focusable tags, text-entry fields, `data-nofocus`, focus traps and
//! visibility, and where a click puts focus.

use super::*;

impl RinchApp {
    /// Whether a node is disabled, and so takes no focus and accepts no edit —
    /// not by Tab, not by a mousedown claim, not from the keyboard.
    ///
    /// **Both spellings count.** `data-disabled` is what the runtime's own
    /// widgets write (`select_widget.rs`, for a disabled `<option>`); plain
    /// `disabled` is what the whole component library writes — `Button`,
    /// `ActionIcon`, `CloseButton`, `TextInput`, `Textarea`, `NumberInput`,
    /// `PasswordInput`, `Checkbox`, `Radio`, `Switch`, `NavLink`, `Pagination`,
    /// `Tabs`, `Accordion`, `DropdownMenu`, `Select`, `Fieldset`. Consulting only the
    /// first left every one of those tabbable, and a disabled `<input>` fully
    /// typable, which is issue #315.
    ///
    /// Both are **boolean attributes** — present means disabled whatever the
    /// value — but by two rules, because they answer to two authorities
    /// (issue #612). HTML `disabled` is read by **presence alone**, the way a
    /// browser reads it: `disabled="false"` disables, measured. rinch's own
    /// `data-disabled` keeps rinch's documented `"false"` escape, which the web
    /// backend implements for its sibling `data-nofocus` too. The probe this
    /// rule replaced demanded the literal `"true"`, which no in-tree writer
    /// produces.
    ///
    /// The rule itself lives in `rinch-dom` ([`rinch_dom::node_is_disabled`]),
    /// below both of its consumers: this focus machinery and CSS
    /// `:disabled`/`:enabled` matching (issue #429). Two hand-rolled copies is
    /// how a control comes to refuse input while still *styling* itself as
    /// enabled. Note CSS is deliberately **narrower** — it applies this rule
    /// only to the elements HTML lets be disabled, while focus applies it to
    /// any node, since rinch lets any `tabindex` node opt out of the Tab
    /// order.
    pub(crate) fn node_is_disabled(node: &rinch_dom::Node) -> bool {
        rinch_dom::node_is_disabled(node)
    }

    /// Whether a node is **read-only**: it focuses, selects and copies like any
    /// other field, but refuses every command that would change its text.
    ///
    /// A weaker thing than [`Self::node_is_disabled`], and the distinction is
    /// the point — `ColorInput` in a non-free-form format is the one in-tree
    /// writer, and it wants the field reachable and copyable while the swatch
    /// owns the value.
    ///
    /// An HTML boolean attribute, so **presence alone**, like `disabled` and
    /// like a browser: `<input readonly="false">` answers `.readOnly === true`
    /// and matches `:read-only` in Chrome 150 (issue #612). To say *writable*,
    /// remove the attribute — which is what a falsey reactive binding does
    /// (`NodeHandle::write_attribute`, #551).
    ///
    /// The `:read-only` half of that is the **oracle, not a description of
    /// desktop**: rinch supports ten pseudo-classes and `:read-only` is not among
    /// them (`rinch_dom::stylesheet::selector_impl`), so this predicate has no CSS
    /// consumer the way `node_is_disabled` has `:disabled`. It is quoted because it
    /// is how a browser answers the markup, which is what #612 aligned to.
    ///
    /// Tag-agnostic, like the rest of the focus machinery: a `<textarea>` is
    /// read-only by the same rule (pinned by
    /// `disabled_input_tests::readonly_false_on_a_textarea_refuses_text_and_is_inert_on_a_select`),
    /// while a `<select>` never reaches this predicate at all — it takes
    /// `FocusTarget::Node`, never `focused_input_node_id`.
    pub(crate) fn node_is_readonly(node: &rinch_dom::Node) -> bool {
        node.attributes().contains_key("readonly")
    }

    /// [`Self::node_is_disabled`] for the node itself, **or** an enclosing
    /// `<fieldset disabled>`.
    ///
    /// `<fieldset>` is the one element whose `disabled` reaches past itself:
    /// HTML disables every descendant control, which is the whole reason the
    /// element exists. The exception HTML also carves — controls inside the
    /// fieldset's **first `<legend>`** stay enabled, so a form can put its own
    /// "enable this section" checkbox there — is honoured too.
    ///
    /// Everything else disables only itself (a disabled `<button>` does not
    /// disable a `<span>` inside it), which is why the Tab collector's own
    /// comment about not skipping subtrees still stands for every other tag.
    pub(crate) fn node_is_disabled_in_tree(tree: &rinch_dom::NodeTree, node_id: u64) -> bool {
        rinch_dom::node_is_disabled_in_tree(tree, node_id)
    }

    /// A node's `tabindex` as an integer, if it carries a parseable one.
    ///
    /// The single spelling of "does this node opt into focus", shared by the
    /// Tab collector, the mousedown claim, the programmatic-focus path and the
    /// arbiter's liveness probe — they must agree, and four hand-rolled copies
    /// of `get("tabindex").and_then(parse)` could not be relied on to.
    ///
    /// Read by HTML's rules for parsing integers (#1138), as a browser reads
    /// it: `" 3"`, `"2.5"` and `"3abc"` are 3, 2 and 3, and a value past `i32`
    /// is not a `tabindex` at all. `i32::from_str` rejected the first three.
    pub(crate) fn node_tabindex(node: &rinch_dom::Node) -> Option<i32> {
        node.attributes()
            .get("tabindex")
            .and_then(rinch_core::dom::parse_html_integer)
    }

    /// The `tabindex` a node **behaves as** — explicit, or implied by its tag
    /// (issue #252).
    ///
    /// An explicit parseable `tabindex` always wins. That is the browser rule,
    /// and it is what keeps the `tabindex="-1"` opt-outs on `NumberInput`'s and
    /// `PasswordInput`'s stepper buttons working unchanged now that a
    /// `<button>` is focusable by tag.
    ///
    /// Otherwise the **implicitly focusable** tags answer `0`: `<button>`,
    /// `<select>`, `<textarea>`, `<input>`, and `<a>` **with a non-empty
    /// `href`** (a bare `<a>` is not a link and is not focusable, in a browser
    /// either). Before this, the desktop Tab order was text fields and `Tree`
    /// nodes and *nothing else* — `Button`, `ActionIcon`, `CloseButton`, `Tab`,
    /// `AccordionControl`, `Pagination`, `DropdownMenuItem`, `NavLink`, every
    /// Modal/Drawer/Alert/Notification closer and the `BorderlessWindow`
    /// controls were all unreachable by keyboard, while the same components are
    /// ordinary Tab stops on `rinch-web`.
    ///
    /// `<summary>` is deliberately **not** in the set: rinch has no `<details>`
    /// disclosure behaviour, so a focusable `<summary>` would be a Tab stop
    /// that does nothing.
    pub(crate) fn effective_tabindex(node: &rinch_dom::Node) -> Option<i32> {
        if let Some(explicit) = Self::node_tabindex(node) {
            return Some(explicit);
        }
        Self::tag_is_focusable(node).then_some(0)
    }

    /// Whether this node's **tag** makes it focusable without a `tabindex`.
    pub(super) fn tag_is_focusable(node: &rinch_dom::Node) -> bool {
        match node.tag() {
            Some("button" | "select" | "textarea" | "input") => true,
            // A link is focusable because it navigates; one with no href does
            // not, and a browser does not focus it either.
            Some("a") => node
                .attributes()
                .get("href")
                .is_some_and(|h| !h.trim().is_empty()),
            _ => false,
        }
    }

    /// Whether focusing this node hands it to the **text engine**
    /// (`FocusTarget::Input`, an `EditableState` over its `value`) rather than
    /// taking it as a generic focusable node.
    ///
    /// `<select>` is excluded whatever handlers it carries, and that is issue
    /// #424: a `<select>` with a change handler writes `data-oninput` like any
    /// other control an app listens to, and branching on that attribute alone
    /// installed an `EditableState` over the select's `value`. Tab onto it
    /// turned it into a typable text field whose keystrokes rewrote `value` and
    /// fired `oninput`. Widening the Tab order (#252) admits every `<select>`,
    /// so the tag has to be tested first or the bug multiplies.
    ///
    /// Two things make a node a text field. Its **element**
    /// ([`Self::node_is_text_entry`]): every text-entry `<input>` and every
    /// `<textarea>`, whether or not the app listens to it, as in a browser —
    /// an uncontrolled field is read later with `live_value()` (issue #2585;
    /// before it, a bare `input { }` was neither focusable as a field nor
    /// editable on desktop). And **`data-oninput`**, for a custom control an
    /// app drives itself, which has no tag of its own. A
    /// `<input type="checkbox">` inside a `Checkbox` is neither (the handler
    /// is on the `<label>`), so it takes generic node focus and Space walks up
    /// to the label's `data-rid`, which is the pattern working as designed.
    pub(crate) fn node_takes_text_focus(node: &rinch_dom::Node) -> bool {
        node.tag() != Some("select")
            && (node.attributes().contains_key("data-oninput") || Self::node_is_text_entry(node))
    }

    /// Whether `node` is a text control by its element alone: a `<textarea>`,
    /// or an `<input>` whose type takes typed text — absent, unknown and
    /// every text type alike ([`crate::menu::input_type_takes_text`]), never
    /// `checkbox`, `radio`, `range`, `color`, `file`, `hidden`, `image` or the
    /// three buttons (issue #2585).
    pub(crate) fn node_is_text_entry(node: &rinch_dom::Node) -> bool {
        match node.tag() {
            Some("textarea") => true,
            Some("input") => node
                .attributes()
                .get("type")
                .is_none_or(crate::menu::input_type_takes_text),
            _ => false,
        }
    }

    /// The `oninput` handler a text field focused on `node` dispatches to:
    /// `Some(Some(id))` for a `data-oninput` control, `Some(None)` for a text
    /// control the app does not listen to ([`Self::node_is_text_entry`],
    /// issue #2585), and `None` when the node is no text field or its
    /// `data-oninput` is malformed — which takes no input claim, as before.
    pub(crate) fn text_field_handler(node: &rinch_dom::Node) -> Option<Option<usize>> {
        match node.attributes().get("data-oninput") {
            Some(s) => s.parse::<usize>().ok().map(Some),
            None => Self::node_is_text_entry(node).then_some(None),
        }
    }

    /// What a pointer press on `hit` does to the keyboard claim.
    ///
    /// The **one** answer to "what does this press focus?" — the mousedown
    /// claim asks it, and so does `handle_click`'s decision about whether to
    /// release the claim. Those two used to disagree (issue #316, item 3): the
    /// release check accepted *any* ancestor, so a press on a nested focusable
    /// — or on an `<input>` — inside the focused node counted as "still inside
    /// it" and the outer node kept the keyboard while the user interacted with
    /// something else.
    ///
    /// The walk runs from the hit node upwards and answers with the first rule
    /// that matches:
    ///
    /// 1. **`data-nofocus`** anywhere on the chain ⇒ [`PressFocus::Preserve`].
    ///    Whatever holds the keyboard keeps it, and the click still fires — the
    ///    `preventDefault()`-on-mousedown mechanism browsers converged on, which
    ///    desktop had no equivalent of (issue #312). It is checked *before* the
    ///    focusable test on the same node, so a `tabindex` toolbar button can
    ///    carry it, and it is checked all the way to the root, so a whole
    ///    toolbar can carry it once instead of every button in it.
    /// 2. **`data-oninput`** ⇒ [`PressFocus::Release`]. An `<input>` inside a
    ///    focusable wrapper belongs to the text engine, which claims it on the
    ///    click path; announcing a gain-then-loss on the wrapper for a press
    ///    that was never the wrapper's would be wrong. Because this is reached
    ///    before rule 1 can see an ancestor, a text field *inside* a
    ///    `data-nofocus` region still focuses normally — a link-URL field in an
    ///    editor toolbar is usable.
    /// 3. **A parseable `tabindex` on an enabled node** ⇒
    ///    [`PressFocus::Node`], the nearest focusable ancestor-or-self, exactly
    ///    as a browser resolves a mousedown's focus target (issue #147,
    ///    decision 2). `-1` counts: it is click-focusable though not tabbable,
    ///    so a click-focused custom control has live Enter/Space and `on_key`
    ///    immediately rather than only after being reached by Tab. The walk
    ///    keeps going after this, to give rule 1 its chance at an ancestor.
    ///
    /// Nothing matched ⇒ [`PressFocus::Release`].
    pub(crate) fn resolve_click_focus(tree: &rinch_dom::NodeTree, hit: Option<u64>) -> PressFocus {
        let mut cur = hit;
        let mut focusable = None;
        while let Some(nid) = cur {
            let Some(node) = tree.get(nid) else { break };
            if Self::node_is_nofocus(node) {
                return PressFocus::Preserve;
            }
            // A control with its own focus machinery is not a generic
            // focusable: the text engine claims `<input>`/`<textarea>` (and
            // any `data-oninput` node) on the click path, and a `<select>` is
            // claimed by its popup. Taking `FocusTarget::Node` first would
            // announce a gain-then-loss on it (issue #314).
            if node.attributes().contains_key("data-oninput")
                || matches!(node.tag(), Some("input" | "textarea" | "select"))
            {
                return PressFocus::Release;
            }
            // `node_is_disabled_in_tree`, **not** `node_is_disabled`: a control
            // inside a `<fieldset disabled>` takes no claim from a press either
            // (issue #315). Load-bearing, and easy to lose — the inline walk this
            // function replaced (before #316 item 3 collapsed the two walks into
            // one) asked the fieldset-aware question, and #312's `PressFocus`
            // rewrite reintroduced the self-only one, so this merge had to choose
            // deliberately: taking the self-only predicate deletes the guarantee
            // while compiling and passing everything else. Pinned by
            // `a_press_on_a_focusable_inside_a_disabled_fieldset_claims_nothing`,
            // which is the only test that separates the two predicates: a disabled
            // `<fieldset>` is the one shape where they disagree.
            if focusable.is_none()
                && !Self::node_is_disabled_in_tree(tree, nid)
                && Self::effective_tabindex(node).is_some()
            {
                focusable = Some(nid);
            }
            cur = node.parent;
        }
        match focusable {
            Some(nid) => PressFocus::Node(nid),
            None => PressFocus::Release,
        }
    }

    /// Whether a node declines to take focus from a pointer press
    /// (`data-nofocus`, issue #312).
    ///
    /// One of rinch's **own** boolean attributes, so it keeps rinch's `"false"`
    /// escape: present means on whatever the value, and only the explicit
    /// `"false"` opts out. `rinch-web` implements the same escape deliberately
    /// (`[data-nofocus]:not([data-nofocus="false" i])`), which is why this is a
    /// convention rather than the desktop quirk the HTML attributes' escape was
    /// (issue #612). The rule is [`rinch_core::dom::data_attr_is_on`], shared
    /// with `data-disabled`'s reader.
    pub(crate) fn node_is_nofocus(node: &rinch_dom::Node) -> bool {
        node.attributes()
            .get("data-nofocus")
            .is_some_and(rinch_core::dom::data_attr_is_on)
    }

    /// Whether a node declares itself a **focus trap** (`data-trap-focus`,
    /// issue #474).
    ///
    /// rinch's third own boolean attribute, so it keeps rinch's `"false"`
    /// escape exactly as `data-nofocus` does, through the one shared rule
    /// [`rinch_core::dom::data_attr_is_on`]. `rinch-web` implements the same
    /// escape (`[data-trap-focus]:not([data-trap-focus="false" i])`), which is
    /// what makes it a convention rather than a desktop quirk.
    ///
    /// Presence is what an overlay writes and *absence* is what it writes when
    /// it closes — `NodeHandle::write_attribute` removes it for a falsey value,
    /// which is why the attribute is in
    /// [`rinch_core::dom::is_boolean_attribute`]. A closed overlay that left
    /// `data-trap-focus="false"` behind would still be skipped by this reader,
    /// but only by the escape; the removal is the guarantee, and the escape is
    /// the backstop.
    pub(crate) fn node_traps_focus(node: &rinch_dom::Node) -> bool {
        node.attributes()
            .get("data-trap-focus")
            .is_some_and(rinch_core::dom::data_attr_is_on)
    }

    /// Whether a node has a box the user could reach — a non-zero layout (or,
    /// for a flowed inline element, a place in an inline formatting context),
    /// and not `visibility: hidden`/`collapse`.
    ///
    /// Shared by the focusable collector and the trap-root search so the two
    /// cannot drift: a closed `Modal`'s root is `display: none`, which is a zero
    /// box, and a trap the collector would find nothing inside must not be
    /// chosen as the root in the first place — that would leave Tab dead for
    /// the rest of the session.
    ///
    /// **A flowed inline element** (`<a href>` in a paragraph, a
    /// `<span tabindex="0">`) owns no Taffy box: its `layout` is a `0x0` ghost
    /// while its text is painted (issue #2963). It is rendered when it is
    /// content of an inline formatting context —
    /// [`rinch_dom::Node::is_flowed_inline_element`], whose `ifc_root` every
    /// IFC pass recomputes, and which an element under a `display: none`
    /// ancestor (inline or block) does not keep. Its width does not matter:
    /// Chrome 158 stops Tab on an empty `<a href></a>`, whose rect is `0x17`.
    pub(super) fn node_is_visible(node: &rinch_dom::Node) -> bool {
        if matches!(
            node.computed_style.visibility,
            rinch_dom::computed_style::VisibilityValue::Hidden
                | rinch_dom::computed_style::VisibilityValue::Collapse
        ) {
            return false;
        }
        node.is_flowed_inline_element() || (node.layout.width > 0.0 && node.layout.height > 0.0)
    }

    /// Whether the subtree at `root` starts out disabled by an ancestor
    /// `<fieldset disabled>` above it.
    ///
    /// [`Self::collect_focusable_nodes_from`] inherits the flag downwards, so a
    /// walk that starts below the root of the document has to be told what it
    /// would have inherited on the way down. Walking up instead of down gives
    /// the same answer, including HTML's carve-out: only the fieldset's *own*
    /// first `<legend>` is exempt from it, and an outer disabled fieldset still
    /// reaches into a nested legend.
    pub(super) fn inherited_disable_above(d: &RinchDocument, root: u64) -> bool {
        let mut child = root;
        let mut cur = d.tree.get(root).and_then(|n| n.parent);
        while let Some(id) = cur {
            let Some(node) = d.tree.get(id) else { break };
            if Self::node_is_disabled(node)
                && node.tag() == Some("fieldset")
                && rinch_dom::first_legend_child(&d.tree, node) != Some(child)
            {
                return true;
            }
            child = id;
            cur = node.parent;
        }
        false
    }
}
