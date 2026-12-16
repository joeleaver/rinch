//! The rebuilt document: what usvg will expand on it, checked, and its text
//! written.

use std::collections::HashSet;
use std::fmt::Write as _;

use super::{Memo, Out};
use crate::svg_image::{MAX_DEPTH, MAX_NODES};

/// Refuse what usvg would expand past [`MAX_DEPTH`] or [`MAX_NODES`].
pub(super) fn expansion(outs: &[Out]) -> Result<(), String> {
    // Per element: (count, height, vertices below), memoised; `None` while
    // in progress (a cycle, which usvg drops).
    fn walk(
        outs: &[Out],
        memo: &mut Memo,
        n: usize,
        depth: usize,
    ) -> Result<(u64, usize, u64), String> {
        let too_deep = || {
            Err(format!(
                "SVG refused: nested more than {MAX_DEPTH} deep once its references are expanded"
            ))
        };
        if depth > MAX_DEPTH {
            return too_deep();
        }
        match memo[n] {
            Some(Some((c, h, v))) => {
                return if depth + h > MAX_DEPTH {
                    too_deep()
                } else {
                    Ok((c, h, v))
                };
            }
            Some(None) => return Ok((0, 0, 0)),
            None => {}
        }
        memo[n] = Some(None);
        let o = &outs[n];
        let (mut count, mut height, mut vertices) = (1u64, 0usize, o.vertices);
        for &k in &o.children {
            let (c, h, v) = walk(outs, memo, k, depth + 1)?;
            count = count.saturating_add(c);
            height = height.max(h + 1);
            vertices = vertices.saturating_add(v);
        }
        for &(attr, t) in &o.resolved {
            if attr == "href" && o.name == "use" {
                let (c, h, v) = walk(outs, memo, t, depth + 1)?;
                count = count.saturating_add(c);
                height = height.max(h + 1);
                vertices = vertices.saturating_add(v);
            }
        }
        // Markers: a copy of the marker at every vertex below, set here or
        // inherited (charged where it is set).
        for &(attr, t) in &o.resolved {
            if attr.starts_with("marker") {
                let (c, h, _) = walk(outs, memo, t, depth + 1)?;
                count = count.saturating_add(c.saturating_mul(vertices.max(1)));
                height = height.max(h + 1);
            }
        }
        if count > MAX_NODES {
            return Err(format!(
                "SVG refused: it expands to more than {MAX_NODES} elements"
            ));
        }
        memo[n] = Some(Some((count, height, vertices)));
        Ok((count, height, vertices))
    }
    let mut memo = vec![None; outs.len()];
    walk(outs, &mut memo, 0, 0).map(|_| ())
}

fn escape(v: &str, out: &mut String) {
    for c in v.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// Write the output, iteratively (it is as deep as the input, bounded by
/// [`MAX_DEPTH`], but a loop costs nothing).
pub(super) fn write_element(
    outs: &[Out],
    root: usize,
    referenced: &HashSet<usize>,
    text: &mut String,
) {
    enum Step {
        Open(usize),
        Close(&'static str),
    }
    let mut stack = vec![Step::Open(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Close(name) => {
                text.push_str("</");
                text.push_str(name);
                text.push('>');
            }
            Step::Open(i) => {
                let o = &outs[i];
                let name = if o.name == "a" { "g" } else { o.name };
                text.push('<');
                text.push_str(name);
                if i == root {
                    text.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
                }
                if referenced.contains(&i) {
                    let _ = write!(text, " id=\"i{i}\"");
                }
                for (a, v) in &o.attrs {
                    text.push(' ');
                    text.push_str(a);
                    text.push_str("=\"");
                    escape(v, text);
                    text.push('"');
                }
                for &(attr, t) in &o.resolved {
                    if attr == "href" {
                        let _ = write!(text, " href=\"#i{t}\"");
                    }
                }
                text.push('>');
                stack.push(Step::Close(name));
                for &k in o.children.iter().rev() {
                    stack.push(Step::Open(k));
                }
            }
        }
    }
}
