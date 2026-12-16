//! States and values (design 2.4).

use accesskit::{HasPopup, Invalid, Node as AkNode, Orientation, Role, Toggled};
use rinch_dom::Node;
use rinch_dom::form_control::step::{StepRange, is_range_input, parse_number};
use rinch_dom::node::RawNodeId;

use crate::derive::{Ctx, Deps};
use crate::role::{input_type, is_text_field};

/// Set `node`'s states on `ak`, recording what they read beyond the node.
pub(crate) fn apply_states(
    ctx: &Ctx<'_>,
    raw: RawNodeId,
    node: &Node,
    role: Role,
    ak: &mut AkNode,
    deps: &mut Deps,
) {
    let attrs = node.attributes();
    let aria_true = |name: &str| attrs.get(name).is_some_and(|v| v.trim() == "true");

    // Checked, pressed.
    let is_check_input =
        node.tag() == Some("input") && matches!(input_type(node).as_str(), "checkbox" | "radio");
    if let Some(t) = attrs.get("aria-checked").and_then(tristate) {
        ak.set_toggled(t);
    } else if is_check_input {
        ak.set_toggled(if attrs.contains_key("checked") {
            Toggled::True
        } else {
            Toggled::False
        });
    } else if role == Role::Button
        && let Some(t) = attrs.get("aria-pressed").and_then(tristate)
    {
        ak.set_toggled(t);
    }

    match attrs.get("aria-expanded").map(str::trim) {
        Some("true") => ak.set_expanded(true),
        Some("false") => ak.set_expanded(false),
        _ => {}
    }

    // Selected: ARIA's, else an `<option>`'s selectedness in its `<select>`.
    match attrs.get("aria-selected").map(str::trim) {
        Some("true") => ak.set_selected(true),
        Some("false") => ak.set_selected(false),
        _ => {
            if node.tag() == Some("option") {
                ak.set_selected(option_selected(ctx, raw, deps));
            }
        }
    }

    // Its own markers, its fieldset's or select's, and an `aria-disabled`
    // around a focusable one (`disabled.rs`, #3762). What it read above
    // itself is in its ancestors' `ClickGate`s, whose change re-derives it.
    if crate::disabled::is_disabled(ctx.tree, node) {
        ak.set_disabled();
    }
    if attrs.contains_key("readonly") || aria_true("aria-readonly") {
        ak.set_read_only();
    }
    if attrs.contains_key("required") || aria_true("aria-required") {
        ak.set_required();
    }
    match attrs.get("aria-invalid").map(str::trim) {
        None | Some("false" | "") => {}
        Some("grammar") => ak.set_invalid(Invalid::Grammar),
        Some("spelling") => ak.set_invalid(Invalid::Spelling),
        Some(_) => ak.set_invalid(Invalid::True),
    }

    // Values.
    if is_text_field(role) {
        if node.tag() == Some("textarea") {
            // Its value is its text children's until it is typed into; a
            // write to one of them must re-derive it.
            deps.nodes.push(raw);
        }
        let value = rinch_dom::form_control::control_value(&ctx.tree.nodes, raw)
            .map(|v| v.into_owned())
            .unwrap_or_default();
        if role == Role::PasswordInput {
            ak.set_value("\u{2022}".repeat(value.chars().count()));
        } else {
            ak.set_value(value);
        }
        if let Some(p) = attrs.get("placeholder").filter(|p| !p.trim().is_empty()) {
            ak.set_placeholder(p.trim());
        }
    }
    if node.tag() == Some("select") && role == Role::ComboBox {
        // The choice shown, read from the options inside.
        deps.nodes.push(raw);
        if let Some(label) = rinch_dom::select::resolve_select_model(ctx.tree, raw).selected_label()
        {
            ak.set_value(label);
        }
    }
    if role == Role::ComboBox && !matches!(node.tag(), Some("select" | "input")) {
        // A select-only combobox (ARIA 1.2, a `div role=combobox` such as
        // rinch's `Select` trigger): its value is the choice it shows.
        let text = crate::text::subtree_text(ctx, raw, None, deps);
        if !text.is_empty() {
            ak.set_value(text);
        }
    }
    numeric_values(node, role, ak);
    if let Some(text) = attrs.get("aria-valuetext").filter(|t| !t.trim().is_empty()) {
        ak.set_value(text.trim());
    }

    // Structure.
    if let Some(level) = heading_level(node) {
        ak.set_level(level);
    }
    if let Some(popup) = attrs.get("aria-haspopup").and_then(has_popup) {
        ak.set_has_popup(popup);
    }
    if aria_true("aria-modal") {
        ak.set_modal();
    }
    match attrs.get("aria-orientation").map(str::trim) {
        Some("horizontal") => ak.set_orientation(Orientation::Horizontal),
        Some("vertical") => ak.set_orientation(Orientation::Vertical),
        _ => {}
    }
    if attrs.contains_key("multiple") && node.tag() == Some("select")
        || aria_true("aria-multiselectable")
    {
        ak.set_multiselectable();
    }
    id_refs(ctx, node, ak, deps);
}

/// `aria-controls` and `aria-activedescendant`: ids of emitted elements only,
/// as the consumer requires of every id it is given.
fn id_refs(ctx: &Ctx<'_>, node: &Node, ak: &mut AkNode, deps: &mut Deps) {
    let attrs = node.attributes();
    let root = ctx.tree.root_id;
    if let Some(list) = attrs.get("aria-controls") {
        let mut controls = Vec::new();
        for id in list.split_ascii_whitespace() {
            deps.ids.push(id.to_string());
            if let Some(t) = ctx.index.element_by_id(ctx.tree, id) {
                controls.push(crate::ids::dom_id(t, root));
            }
        }
        if !controls.is_empty() {
            ak.set_controls(controls);
        }
    }
    if let Some(id) = attrs
        .get("aria-activedescendant")
        .map(str::trim)
        .filter(|i| !i.is_empty())
    {
        deps.ids.push(id.to_string());
        if let Some(t) = ctx.index.element_by_id(ctx.tree, id) {
            ak.set_active_descendant(crate::ids::dom_id(t, root));
        }
    }
}

/// Whether `<option>` `raw` is its `<select>`'s choice.
fn option_selected(ctx: &Ctx<'_>, raw: RawNodeId, deps: &mut Deps) -> bool {
    let mut cur = ctx.tree.get(raw).and_then(|n| n.parent);
    while let Some(p) = cur {
        let Some(pn) = ctx.tree.get(p) else { break };
        if pn.tag() == Some("select") {
            deps.nodes.push(p);
            let model = rinch_dom::select::resolve_select_model(ctx.tree, p);
            if pn.attributes().contains_key("multiple") {
                return ctx.tree.nodes[raw].attributes().contains_key("selected");
            }
            return model.selected().is_some_and(|o| o.node_id == raw);
        }
        cur = pn.parent;
    }
    ctx.tree.nodes[raw].attributes().contains_key("selected")
}

fn numeric_values(node: &Node, role: Role, ak: &mut AkNode) {
    let attrs = node.attributes();
    let num = |name: &str| attrs.get(name).and_then(|v| v.trim().parse::<f64>().ok());
    if let Some(v) = num("aria-valuenow") {
        ak.set_numeric_value(v);
    }
    if let Some(v) = num("aria-valuemin") {
        ak.set_min_numeric_value(v);
    }
    if let Some(v) = num("aria-valuemax") {
        ak.set_max_numeric_value(v);
    }
    let native = node.tag() == Some("input") && matches!(role, Role::Slider | Role::SpinButton)
        || matches!(node.tag(), Some("progress" | "meter"));
    if !native {
        return;
    }
    let ranged = role == Role::Slider;
    // A range or number input's numbers as the input itself reads them
    // (#3714): a range's value sanitized onto its range and step (its
    // default halfway), a maximum below the minimum read as the minimum, a
    // number's value only when it is one, and `step=any` no step. What an
    // assistive technology reads is then what stepping starts from.
    let (min, max, value, step) = match StepRange::of(node) {
        Some(r) => (
            r.min,
            r.max,
            if is_range_input(node) {
                Some(r.range_value(attrs.get("value")))
            } else {
                attrs.get("value").and_then(parse_number).map(|(v, _)| v)
            },
            r.step,
        ),
        None => {
            let min = num("min").or(ranged.then_some(0.0));
            let max = num("max").or(ranged.then_some(100.0));
            let value = num("value").or_else(|| match (min, max) {
                // A slider with no value sits halfway, as HTML defaults one.
                (Some(lo), Some(hi)) if ranged => Some(lo + (hi - lo) / 2.0),
                _ => None,
            });
            (min, max, value, num("step").or(ranged.then_some(1.0)))
        }
    };
    if ak.numeric_value().is_none()
        && let Some(v) = value
    {
        ak.set_numeric_value(v);
    }
    if ak.min_numeric_value().is_none()
        && let Some(v) = min
    {
        ak.set_min_numeric_value(v);
    }
    if ak.max_numeric_value().is_none()
        && let Some(v) = max
    {
        ak.set_max_numeric_value(v);
    }
    if let Some(step) = step {
        ak.set_numeric_value_step(step);
    }
}

fn heading_level(node: &Node) -> Option<usize> {
    if let Some(l) = node
        .attributes()
        .get("aria-level")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&l| l > 0)
    {
        return Some(l);
    }
    match node.tag()? {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

fn tristate(v: &str) -> Option<Toggled> {
    match v.trim() {
        "true" => Some(Toggled::True),
        "false" => Some(Toggled::False),
        "mixed" => Some(Toggled::Mixed),
        _ => None,
    }
}

fn has_popup(v: &str) -> Option<HasPopup> {
    match v.trim() {
        "true" | "menu" => Some(HasPopup::Menu),
        "listbox" => Some(HasPopup::Listbox),
        "tree" => Some(HasPopup::Tree),
        "grid" => Some(HasPopup::Grid),
        "dialog" => Some(HasPopup::Dialog),
        _ => None,
    }
}
