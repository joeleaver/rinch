//! The text of a subtree (design 2.3), read for names from contents, labels
//! and `aria-labelledby` targets.

use rinch_dom::node::RawNodeId;
use rinch_dom::{Node, NodeKind};

use crate::derive::{Ctx, Deps};
use crate::role::{input_type, is_emitted};

/// Whether `node` is hidden from assistive technology with its whole
/// subtree: `hidden`, `aria-hidden="true"` or `display: none` on the node
/// itself, or a white-space-only text node. AccessKit leaves a hidden node's
/// whole subtree out, so a node under a hidden ancestor needs no flag of its
/// own. `visibility` is not among them: a descendant can make itself visible
/// again ([`is_invisible`]).
pub(crate) fn is_hidden(node: &Node) -> bool {
    use rinch_dom::computed_style::DisplayValue;
    match &node.kind {
        NodeKind::Text(t) => t.content.chars().all(char::is_whitespace),
        NodeKind::Element(_) => {
            let attrs = node.attributes();
            attrs.contains_key("hidden")
                || attrs.get("aria-hidden") == Some("true")
                || node.computed_style.display == DisplayValue::None
        }
        _ => false,
    }
}

/// Whether element `node` is `visibility: hidden` or `collapse`: left out of
/// the tree itself, with its own text, while a descendant that is
/// `visibility: visible` again is exposed, as Chrome exposes it (#3671).
/// The value is inherited, so a descendant that does not reset it is
/// invisible too.
pub(crate) fn is_invisible(node: &Node) -> bool {
    use rinch_dom::computed_style::VisibilityValue;
    node.is_element() && node.computed_style.visibility != VisibilityValue::Visible
}

/// Append `text` to `out` with its white space collapsed to single spaces.
pub(crate) fn push_collapsed(out: &mut String, text: &str) {
    // Two pieces with no white space between them are one word
    // (`Save<b>s</b>`), so only a piece that starts with white space, or a
    // second word of one piece, is spaced from what came before.
    for (i, word) in text.split_whitespace().enumerate() {
        let spaced = i > 0 || text.starts_with(char::is_whitespace);
        if spaced && !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push_str(word);
    }
    if text.ends_with(char::is_whitespace) && !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
}

/// The text of `root`'s subtree, hidden descendants skipped, white space
/// collapsed, `skip` (the control a label names) left out. Records `root` as
/// read, so any change inside it re-derives the reader.
pub(crate) fn subtree_text(
    ctx: &Ctx<'_>,
    root: RawNodeId,
    skip: Option<RawNodeId>,
    deps: &mut Deps,
) -> String {
    subtree_text_as(ctx, root, skip, false, deps)
}

/// The text of an `aria-labelledby` or `aria-describedby` target. accname
/// reads a target that is itself hidden, so when `root` is
/// `visibility: hidden` its invisible text counts, as it does in Chrome
/// (`display: none` on the target is already not looked at: only its
/// descendants are tested).
pub(crate) fn referenced_subtree_text(ctx: &Ctx<'_>, root: RawNodeId, deps: &mut Deps) -> String {
    let invisible = ctx.tree.get(root).is_some_and(is_invisible);
    subtree_text_as(ctx, root, None, invisible, deps)
}

fn subtree_text_as(
    ctx: &Ctx<'_>,
    root: RawNodeId,
    skip: Option<RawNodeId>,
    with_invisible: bool,
    deps: &mut Deps,
) -> String {
    deps.nodes.push(root);
    let mut out = String::new();
    if let Some(node) = ctx.tree.get(root) {
        let walk = Walk {
            ctx,
            skip,
            with_invisible,
        };
        walk.collect(node, &mut out, 0);
    }
    out.trim().to_string()
}

/// Deeper than any real document: a guard against a pathological tree, not a
/// limit anyone meets.
const MAX_DEPTH: usize = 256;

/// One subtree's text gathering: what to leave out, and whether
/// `visibility: hidden` text counts (inside a hidden referenced target).
struct Walk<'a, 'b> {
    ctx: &'a Ctx<'b>,
    skip: Option<RawNodeId>,
    with_invisible: bool,
}

impl Walk<'_, '_> {
    fn invisible(&self, node: &Node) -> bool {
        !self.with_invisible && is_invisible(node)
    }

    fn collect(&self, node: &Node, out: &mut String, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let ctx = self.ctx;
        for &child_id in &node.children {
            if Some(child_id) == self.skip {
                continue;
            }
            let Some(child) = ctx.tree.get(child_id) else {
                continue;
            };
            match &child.kind {
                // Text takes its parent's visibility.
                NodeKind::Text(t) if !self.invisible(node) => push_collapsed(out, &t.content),
                NodeKind::Element(_) => {
                    if !is_emitted(child) || is_hidden(child) {
                        continue;
                    }
                    // An invisible element contributes only what is visible
                    // again inside it.
                    if !self.invisible(child)
                        && let Some(text) = embedded_text(ctx, child_id, child)
                    {
                        push_collapsed(out, &text);
                        push_collapsed(out, " ");
                    } else {
                        self.collect(child, out, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }
}

/// What an element inside a name contributes in place of its children: its
/// `aria-label`, an image's `alt`, a field's value, a `<select>`'s choice.
fn embedded_text(ctx: &Ctx<'_>, id: RawNodeId, node: &Node) -> Option<String> {
    let attrs = node.attributes();
    if let Some(label) = attrs.get("aria-label").filter(|l| !l.trim().is_empty()) {
        return Some(label.to_string());
    }
    match node.tag()? {
        "img" => Some(attrs.get("alt").unwrap_or("").to_string()),
        // Its children are presentational (`tree.rs` sends none of them).
        "svg" => Some(String::new()),
        "input" => match input_type(node).as_str() {
            "checkbox" | "radio" | "hidden" | "file" => Some(String::new()),
            "button" | "submit" | "reset" => Some(attrs.get("value").unwrap_or("").to_string()),
            _ => rinch_dom::form_control::control_value(&ctx.tree.nodes, id).map(|v| v.into()),
        },
        "textarea" => rinch_dom::form_control::control_value(&ctx.tree.nodes, id).map(|v| v.into()),
        "select" => Some(
            rinch_dom::select::resolve_select_model(ctx.tree, id)
                .selected_label()
                .unwrap_or("")
                .to_string(),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::push_collapsed;

    #[test]
    fn white_space_collapses_across_pieces() {
        let mut s = String::new();
        push_collapsed(&mut s, "  Save\n ");
        push_collapsed(&mut s, "all");
        push_collapsed(&mut s, " files ");
        push_collapsed(&mut s, "now");
        push_collapsed(&mut s, "!");
        assert_eq!(s.trim(), "Save all files now!");
    }
}
