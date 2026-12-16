//! An SVG file, rebuilt within rinch's profile (#2111, the fourth review of
//! #2125): what usvg is given is not the file but a new document this module
//! writes from roxmltree's reading of it.
//!
//! Four rounds of review broke a checker that read the original document
//! while usvg read the same text its own way: every place the two readings
//! differed (an `<image>`'s children, which `url()` a duplicate id names,
//! how path data is tokenised) was a way past the checks. So the checks no
//! longer read the original. [`sanitize`] builds a new document holding only
//! the profile — the elements and attributes it allows, each value written
//! back from its parsed form — with every id unique and every reference
//! resolved by this module, and counts what usvg will expand on that
//! document. usvg then reads the text written here and nothing else: the
//! checker and the renderer read one document.
//!
//! - **Elements** outside the profile that a renderer draws refuse the file
//!   (see `svg_image`'s module doc for the list). Ignored ones (`text`,
//!   `image`, `foreignObject`, `title`, `desc`, `metadata`, `style`, other
//!   namespaces and unknown names) are left out of the output, children and
//!   all.
//! - **Ids**: the first emitted element with an id keeps it; a later one
//!   loses it. Ids are renamed (`i<n>`), and only referenced elements get
//!   one.
//! - **References** (`href`, and `url()` in `fill`, `stroke`, `clip-path`,
//!   `mask`, `filter` and the markers, from attributes, `style=""` and
//!   `<style>`) are resolved against the emitted elements and kept only when
//!   they name one of the right kind; otherwise they are dropped (a paint
//!   falls back to its fallback, or `none`).
//! - **CSS** is inlined: each `<style>` rule (within the profile's selector
//!   forms) is matched against the original tree, its declarations applied
//!   by specificity and order between the presentation attributes and the
//!   element's own `style=""`, and written out as attributes. No `<style>`
//!   reaches usvg, so its CSS matching never runs.
//! - **Values** are parsed and re-emitted: path data through svgtypes'
//!   simplifying parser (absolute `M`/`L`/`C`/`Q`/`Z`, which also gives the
//!   real vertex count), points, transforms (as `matrix`), lengths, colours,
//!   paints, number lists; a keyword only from a safe character set. A value
//!   that does not parse is dropped.

use std::collections::{HashMap, HashSet};

use resvg::usvg::roxmltree::{Document, Node};

use crate::svg_image::{MAX_FILTER_PRIMITIVES, MAX_GRADIENT_STOPS, MAX_MERGE_NODES, MAX_SELECTORS};

mod css;
mod output;
mod profile;
mod values;

use css::{parse_declarations, parse_sheet, selector_matches};
use output::{expansion, write_element};
use profile::{DROPPED, FILTERS, KEPT, ONE_LEVEL, SVG_NS, USVG_ELEMENTS};
use values::{Kind, Want, attribute_kind, path_data, property_kind, sanitize_value};

#[cfg(test)]
mod tests;

/// The most steps CSS selector matching may take (an element, a rule, an
/// ancestor or sibling looked at).
const MAX_MATCH_STEPS: u64 = 20_000_000;

fn refuse<T>(why: impl std::fmt::Display) -> Result<T, String> {
    Err(format!("SVG refused: outside the supported profile: {why}"))
}

/// An element of the output.
struct Out<'a, 'i> {
    node: Node<'a, 'i>,
    name: &'static str,
    children: Vec<usize>,
    /// Attributes written as they are, value already re-emitted.
    attrs: Vec<(&'static str, String)>,
    /// References to resolve: (attribute, kind wanted, id, paint fallback).
    refs: Vec<(&'static str, Want, String, Option<String>)>,
    /// References resolved: (attribute, target, copies usvg makes).
    resolved: Vec<(&'static str, usize)>,
    /// The vertices of its geometry (path segments, points, a line's two).
    vertices: u64,
}

fn static_name(name: &str) -> Option<&'static str> {
    KEPT.iter()
        .chain(FILTERS.iter())
        .chain(["feMergeNode"].iter())
        .find(|k| **k == name)
        .copied()
}

fn static_attr(name: &str) -> &'static str {
    // Leaked once per distinct name: the names are a fixed vocabulary.
    thread_local! {
        static NAMES: std::cell::RefCell<HashMap<String, &'static str>> =
            std::cell::RefCell::new(HashMap::new());
    }
    NAMES.with_borrow_mut(|m| {
        if let Some(n) = m.get(name) {
            return *n;
        }
        let n: &'static str = Box::leak(name.to_string().into_boxed_str());
        m.insert(name.to_string(), n);
        n
    })
}

// ---------------------------------------------------------------- the build

/// Where a declaration comes from, for the cascade: (origin — attribute 0,
/// stylesheet 1, `style=""` 2, each plus 2 when `!important` — unused,
/// specificity, rule order).
type Priority = (u8, u8, (u32, u32, u32), usize);

/// Per element while counting: `None` before, `Some(None)` in progress (a
/// cycle, which usvg drops), else (count, height, vertices below).
type Memo = Vec<Option<Option<(u64, usize, u64)>>>;

/// The sanitized document's text (see the module doc), or why the file is
/// refused.
pub(crate) fn sanitize(doc: &Document) -> Result<String, String> {
    // Every `<style>` in the document, wherever it is.
    let mut rules = Vec::new();
    for style in doc.descendants().filter(|n| n.has_tag_name("style")) {
        for text in style.children().filter_map(|c| c.text()) {
            rules.extend(parse_sheet(text)?);
        }
    }
    if rules.iter().map(|r| r.selectors.len()).sum::<usize>() > MAX_SELECTORS {
        return refuse(format!("more than {MAX_SELECTORS} CSS selectors"));
    }

    // 1. The elements kept, in document order.
    let mut outs: Vec<Out> = Vec::new();
    let root = doc.root_element();
    let mut stack: Vec<(Node, Option<usize>)> = vec![(root, None)];
    while let Some((node, parent)) = stack.pop() {
        if !node.is_element() {
            continue;
        }
        if !matches!(node.tag_name().namespace(), None | Some(SVG_NS)) {
            continue;
        }
        let name = node.tag_name().name();
        if DROPPED.contains(&name) || !USVG_ELEMENTS.contains(&name) {
            continue;
        }
        let parent_name = parent.map(|p| outs[p].name);
        let ok = match parent_name {
            Some("filter") => FILTERS.contains(&name),
            Some("feMerge") => name == "feMergeNode",
            Some(p) if p.starts_with("fe") => false,
            _ => KEPT.contains(&name),
        };
        if !ok {
            return refuse(format!("the element <{name}>"));
        }
        let count = |pred: &dyn Fn(Node) -> bool| node.children().filter(|c| pred(*c)).count();
        match name {
            "filter" => {
                let n = count(&|c| c.is_element());
                if n > MAX_FILTER_PRIMITIVES {
                    return refuse(format!(
                        "a filter of {n} primitives (at most {MAX_FILTER_PRIMITIVES})"
                    ));
                }
            }
            "feMerge" => {
                let n = count(&|c| c.is_element());
                if n > MAX_MERGE_NODES {
                    return refuse(format!(
                        "an feMerge of {n} inputs (at most {MAX_MERGE_NODES})"
                    ));
                }
            }
            "linearGradient" | "radialGradient" => {
                let n = count(&|c| c.has_tag_name("stop"));
                if n > MAX_GRADIENT_STOPS {
                    return refuse(format!(
                        "a gradient of {n} stops (at most {MAX_GRADIENT_STOPS})"
                    ));
                }
            }
            _ => {}
        }
        let index = outs.len();
        outs.push(Out {
            node,
            name: static_name(name).expect("a kept name"),
            children: Vec::new(),
            attrs: Vec::new(),
            refs: Vec::new(),
            resolved: Vec::new(),
            vertices: 0,
        });
        if let Some(p) = parent {
            outs[p].children.push(index);
        }
        let kids: Vec<Node> = node.children().filter(|c| c.is_element()).collect();
        for kid in kids.into_iter().rev() {
            stack.push((kid, Some(index)));
        }
    }
    if outs.is_empty() {
        return refuse("no root");
    }

    // 2. Ids: each to the emitted elements that carry it, in document order.
    // A reference resolves to the first of them of the kind it wants (a
    // file that reuses an id for a path and its gradient means the
    // gradient), and the output gives every element its own id.
    let mut ids: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, o) in outs.iter().enumerate() {
        if let Some(id) = o.node.attribute("id") {
            ids.entry(id).or_default().push(i);
        }
    }

    // 3. Attributes: the cascade, each value re-emitted.
    let mut steps = 0u64;
    for o in outs.iter_mut() {
        let node = o.node;
        let name = o.name;
        // (value, priority): attribute 0, CSS (1, important, specificity,
        // order), `style=""` 2 (or 3 when important).
        let mut props: HashMap<String, (String, Priority)> = HashMap::new();
        let mut set = |p: &str, v: &str, prio: (u8, u8, (u32, u32, u32), usize)| {
            let p = if p == "marker" { "marker-*" } else { p };
            let names: Vec<&str> = if p == "marker-*" {
                vec!["marker-start", "marker-mid", "marker-end"]
            } else {
                vec![p]
            };
            for p in names {
                let e = props
                    .entry(p.to_string())
                    .or_insert((String::new(), (0, 0, (0, 0, 0), 0)));
                if e.0.is_empty() || prio >= e.1 {
                    *e = (v.to_string(), prio);
                }
            }
        };
        // Attributes in no namespace only: an editor's `sodipodi:cx` is not
        // `cx`.
        let plain = || node.attributes().filter(|a| a.namespace().is_none());
        for a in plain() {
            if property_kind(a.name()).is_some() {
                set(a.name(), a.value(), (0, 0, (0, 0, 0), 0));
            }
        }
        for (order, rule) in rules.iter().enumerate() {
            for sel in &rule.selectors {
                if steps > MAX_MATCH_STEPS {
                    return refuse("CSS that takes too long to match");
                }
                if selector_matches(sel, node, &mut steps) {
                    for (p, v, important) in &rule.declarations {
                        set(
                            p,
                            v,
                            (1 + 2 * u8::from(*important), 0, sel.specificity, order),
                        );
                    }
                }
            }
        }
        if let Some(style) = node.attribute("style") {
            for (p, v, important) in parse_declarations(style) {
                set(&p, &v, (2 + 2 * u8::from(important), 0, (0, 0, 0), 0));
            }
        }
        let mut attrs: Vec<(&'static str, String)> = Vec::new();
        let mut refs = Vec::new();
        let mut handle = |attr: &str, kind: Kind, value: &str| match sanitize_value(kind, value) {
            Some(Ok(v)) => attrs.push((static_attr(attr), v)),
            Some(Err((want, id, fallback))) => refs.push((static_attr(attr), want, id, fallback)),
            None => {}
        };
        let mut names: Vec<&String> = props.keys().collect();
        names.sort();
        for p in names {
            if let Some(kind) = property_kind(p) {
                handle(p, kind, &props[p].0);
            }
        }
        for a in plain() {
            if let Some(kind) = attribute_kind(a.name()) {
                handle(a.name(), kind, a.value());
            }
        }
        // `href` / `xlink:href` (the namespace is the attribute's, not the
        // name's): only on `<use>` and a gradient.
        if let Some(href) = node
            .attributes()
            .find(|a| {
                a.name() == "href"
                    && matches!(a.namespace(), None | Some("http://www.w3.org/1999/xlink"))
            })
            .map(|a| a.value())
        {
            let want = match name {
                "use" => Some(Want::Drawable),
                "linearGradient" | "radialGradient" => Some(Want::Gradient),
                _ => None,
            };
            if let (Some(want), Some(id)) = (want, href.trim().strip_prefix('#')) {
                refs.push(("href", want, id.to_string(), None));
            }
        }
        let vertices = match name {
            "path" => node.attribute("d").map_or(0, |d| path_data(d).1),
            "polyline" | "polygon" => node
                .attribute("points")
                .map_or(0, |p| svgtypes::PointsParser::from(p).count() as u64),
            "line" => 2,
            _ => 0,
        };
        o.attrs = attrs;
        o.refs = refs;
        o.vertices = vertices;
    }

    // 4. References: to an emitted element of the right kind, or dropped.
    for i in 0..outs.len() {
        let refs = std::mem::take(&mut outs[i].refs);
        for (attr, want, id, fallback) in refs {
            let target = ids.get(id.as_str()).and_then(|ts| {
                ts.iter()
                    .copied()
                    .find(|&t| want.accepts(outs[t].name) && t != i)
            });
            match target {
                Some(t) => {
                    outs[i].resolved.push((attr, t));
                    let mut v = format!("url(#i{t})");
                    if let Some(f) = fallback {
                        v.push(' ');
                        v.push_str(&f);
                    }
                    if attr != "href" {
                        outs[i].attrs.push((attr, v));
                    }
                }
                None => {
                    if want == Want::PaintServer {
                        outs[i]
                            .attrs
                            .push((attr, fallback.unwrap_or_else(|| "none".into())));
                    }
                }
            }
        }
    }

    // 5. One level: nothing a clip path, mask, pattern or marker draws
    // (following `<use>`) uses another.
    for i in 0..outs.len() {
        if !ONE_LEVEL.contains(&outs[i].name) {
            continue;
        }
        let mut seen = HashSet::new();
        let mut inner = vec![i];
        while let Some(n) = inner.pop() {
            if !seen.insert(n) {
                continue;
            }
            for &(attr, t) in &outs[n].resolved {
                if ONE_LEVEL.contains(&outs[t].name) {
                    return refuse(format!(
                        "a <{}> that uses a <{}>",
                        outs[i].name, outs[t].name
                    ));
                }
                if attr == "href" {
                    inner.push(t);
                }
            }
            inner.extend(outs[n].children.iter().copied());
        }
    }

    // 6. What usvg will expand: `<use>` copies its target, a marker is drawn
    // at every vertex of what it is set on; the rest are shared.
    expansion(&outs)?;

    // 7. The text usvg is given.
    let referenced: HashSet<usize> = outs
        .iter()
        .flat_map(|o| o.resolved.iter().map(|&(_, t)| t))
        .collect();
    let mut text = String::new();
    write_element(&outs, 0, &referenced, &mut text);
    Ok(text)
}
