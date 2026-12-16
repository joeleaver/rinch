//! Names and descriptions (design 2.3), the accname order cut to what rinch
//! has: `aria-labelledby`, `aria-label`, `<label>`s, `alt`, the contents for
//! the roles named by them, then `title` and `placeholder`.

use accesskit::Role;
use rinch_dom::Node;
use rinch_dom::node::RawNodeId;

use crate::derive::{Ctx, Deps, in_tree_order};
use crate::role::{is_labelable, is_text_field, name_from_contents};
use crate::text::subtree_text;

/// Where a name came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NameFrom {
    /// `aria-labelledby` or `aria-label`: the author's own name, which a live
    /// region keeps (design 4.3).
    Aria,
    /// `title`, which the description then does not repeat.
    Title,
    /// Anything else, or no name.
    Other,
}

/// The name of element `raw`, and where it came from.
pub(crate) fn name(
    ctx: &Ctx<'_>,
    raw: RawNodeId,
    node: &Node,
    role: Role,
    deps: &mut Deps,
) -> (Option<String>, NameFrom) {
    use NameFrom::{Aria, Other, Title};
    let attrs = node.attributes();
    if let Some(ids) = attrs.get("aria-labelledby")
        && let Some(text) = referenced_text(ctx, ids, deps)
    {
        return (Some(text), Aria);
    }
    if let Some(label) = attrs
        .get("aria-label")
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        return (Some(label.to_string()), Aria);
    }
    if is_labelable(node)
        && let Some(text) = label_text(ctx, raw, node, deps)
    {
        return (Some(text), Other);
    }
    if (matches!(node.tag(), Some("img" | "area"))
        || (node.tag() == Some("input") && attrs.get("type") == Some("image")))
        && let Some(alt) = attrs.get("alt").map(str::trim).filter(|a| !a.is_empty())
    {
        return (Some(alt.to_string()), Other);
    }
    if node.tag() == Some("input")
        && matches!(
            attrs.get("type").map(str::to_ascii_lowercase).as_deref(),
            Some("button" | "submit" | "reset")
        )
        && let Some(v) = attrs.get("value").map(str::trim).filter(|v| !v.is_empty())
    {
        return (Some(v.to_string()), Other);
    }
    if name_from_contents(role) {
        let text = subtree_text(ctx, raw, None, deps);
        if !text.is_empty() {
            return (Some(text), Other);
        }
    }
    if let Some(title) = attrs.get("title").map(str::trim).filter(|t| !t.is_empty()) {
        return (Some(title.to_string()), Title);
    }
    if is_text_field(role)
        && let Some(p) = attrs
            .get("placeholder")
            .map(str::trim)
            .filter(|p| !p.is_empty())
    {
        return (Some(p.to_string()), Other);
    }
    (None, Other)
}

/// The description: `aria-describedby`'s text, else a `title` the name did
/// not use.
pub(crate) fn description(
    ctx: &Ctx<'_>,
    node: &Node,
    name_used_title: bool,
    deps: &mut Deps,
) -> Option<String> {
    let attrs = node.attributes();
    if let Some(ids) = attrs.get("aria-describedby")
        && let Some(text) = referenced_text(ctx, ids, deps)
    {
        return Some(text);
    }
    if name_used_title {
        return None;
    }
    attrs
        .get("title")
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// The text of the elements an id list names, joined by spaces. Each id is
/// watched whether or not it names anything yet, so a target that arrives
/// later names its referrer.
fn referenced_text(ctx: &Ctx<'_>, ids: &str, deps: &mut Deps) -> Option<String> {
    let mut parts = Vec::new();
    for id in ids.split_ascii_whitespace() {
        deps.ids.push(id.to_string());
        let Some(target) = ctx.index.element_by_id(ctx.tree, id) else {
            continue;
        };
        let t = &ctx.tree.nodes[target];
        let text = match t
            .attributes()
            .get("aria-label")
            .filter(|l| !l.trim().is_empty())
        {
            Some(label) => {
                deps.nodes.push(target);
                label.trim().to_string()
            }
            None => crate::text::referenced_subtree_text(ctx, target, deps),
        };
        if !text.is_empty() {
            parts.push(text);
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// The text of a form control's labels: the `<label for>`s naming its `id`
/// (when it is the first element with that id), then an enclosing `<label>`
/// with no `for` whose first labelable descendant it is. The control's own
/// text is left out of each.
fn label_text(ctx: &Ctx<'_>, raw: RawNodeId, node: &Node, deps: &mut Deps) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(id) = node.attributes().get("id").filter(|v| !v.is_empty()) {
        deps.ids.push(id.to_string());
        if ctx.index.element_by_id(ctx.tree, id) == Some(raw)
            && let Some(labels) = ctx.index.label_for.get(id)
        {
            for label in in_tree_order(ctx.tree, labels) {
                let text = subtree_text(ctx, label, Some(raw), deps);
                if !text.is_empty() {
                    parts.push(text);
                }
            }
        }
    }
    let mut cur = node.parent;
    while let Some(p) = cur {
        let Some(pn) = ctx.tree.get(p) else { break };
        if pn.tag() == Some("label") {
            // The label is read whatever it labels, so a change to which
            // control comes first inside it re-derives this one.
            deps.nodes.push(p);
            if !pn.attributes().contains_key("for") && first_labelable(ctx, p) == Some(raw) {
                let text = subtree_text(ctx, p, Some(raw), deps);
                if !text.is_empty() {
                    parts.push(text);
                }
            }
            break;
        }
        cur = pn.parent;
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// A label's first labelable descendant, in tree order.
fn first_labelable(ctx: &Ctx<'_>, label: RawNodeId) -> Option<RawNodeId> {
    let mut stack: Vec<RawNodeId> = ctx
        .tree
        .get(label)?
        .children
        .iter()
        .rev()
        .copied()
        .collect();
    while let Some(n) = stack.pop() {
        let Some(node) = ctx.tree.get(n) else {
            continue;
        };
        if is_labelable(node) {
            return Some(n);
        }
        stack.extend(node.children.iter().rev().copied());
    }
    None
}
