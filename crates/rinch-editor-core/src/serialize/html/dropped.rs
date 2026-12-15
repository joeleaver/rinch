//! What the HTML import drops from a table, for strict Markdown reading to
//! report.

use std::collections::BTreeMap;

use super::*;

/// An attribute the HTML import would drop or degrade, as strict Markdown
/// reading reports it for an HTML table block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DroppedAttr {
    /// An `<a>` whose `href` [`is_safe_url`] refuses.
    UnsafeLink,
    /// An `<img>` whose `src` [`is_safe_url`] refuses.
    UnsafeImage,
    /// Any other attribute, or value, the import does not carry into the model.
    Other,
}

/// Whether the schema's node type `name` keeps an app's data attributes.
fn keeps_data_attrs(schema: &Schema, name: &str) -> bool {
    schema.node(name).is_some_and(|spec| spec.data_attrs)
}

/// The first attribute in `html` that [`slice_from_html`] would not carry into
/// the document (or an element it keeps other than as a browser shows it,
/// [`dropped_element`]), for the tags a table block may hold: `href`/`title`/`target`
/// (`rel` is the writer's own) on `<a>`, `src`/`alt`/`title`, a `width` the
/// import keeps (`image_width`) and, when `img_data_attrs` (the schema's
/// `image` keeps them), every app data attribute on `<img>`,
/// `colspan`/`rowspan` in range on a cell, `style` holding only `text-align` on
/// a paragraph or heading, `start` on `<ol>`, and a `style` of safe colours on
/// `<span>` (`color`, `background-color`) and `<mark>` (`background-color`).
pub(crate) fn dropped_table_attr(html: &str, schema: &Schema) -> Option<DroppedAttr> {
    let img_data_attrs = keeps_data_attrs(schema, "image");
    fn style_is(style: &str, ok: &dyn Fn(&str, &str) -> bool) -> bool {
        crate::serialize::style_scan::style_declarations(style)
            .into_iter()
            .all(|(name, value)| ok(&name.to_ascii_lowercase(), value.trim()))
    }
    fn element(
        tag: &str,
        attributes: &[(String, String)],
        in_task_list: bool,
        img_data_attrs: bool,
        schema: &Schema,
    ) -> Option<DroppedAttr> {
        let mut data_seen = 0usize;
        // A `<div>` is kept only as a block atom's element ([`writes_as_div`]),
        // with the data attributes that atom keeps.
        let div_atom = (tag == "div")
            .then(|| attr(attributes, PM_TYPE))
            .flatten()
            .and_then(|name| schema.node_type(name.trim()))
            .filter(|nt| writes_as_div(nt));
        if tag == "div" && div_atom.is_none() {
            return Some(DroppedAttr::Other);
        }
        let div_data_attrs = div_atom.is_some_and(|nt| nt.spec().data_attrs);
        for (name, value) in attributes {
            let kept = match (tag, name.as_str()) {
                ("ul", TASK_TYPE) => value.trim() == TASK_LIST,
                ("li", TASK_TYPE) => in_task_list && value.trim() == TASK_ITEM,
                ("li", TASK_CHECKED) => in_task_list && matches!(value.trim(), "true" | "false"),
                ("a", "href") if !is_safe_url(value, false) => {
                    return Some(DroppedAttr::UnsafeLink);
                }
                ("img", "src") if !is_safe_url(value, true) => {
                    return Some(DroppedAttr::UnsafeImage);
                }
                ("a", "href" | "title" | "target" | "rel") | ("img", "src" | "alt" | "title") => {
                    true
                }
                // Each one the import keeps: a valid, unreserved name with a
                // value inside the bound, at most `MAX_DATA_ATTRS` of them.
                ("img", name) if img_data_attrs && crate::schema::is_app_data_attr(name) => {
                    data_seen += 1;
                    value.len() <= crate::schema::MAX_DATA_ATTR_VALUE
                        && data_seen <= crate::schema::MAX_DATA_ATTRS
                }
                ("img", "width") => image_width(value).is_some(),
                // A paragraph's or a heading's, as the image's.
                ("p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6", name)
                    if crate::schema::is_app_data_attr(name)
                        && keeps_data_attrs(
                            schema,
                            if tag == "p" { "paragraph" } else { "heading" },
                        ) =>
                {
                    data_seen += 1;
                    value.len() <= crate::schema::MAX_DATA_ATTR_VALUE
                        && data_seen <= crate::schema::MAX_DATA_ATTRS
                }
                ("div", PM_TYPE) => true,
                ("div", name) if div_data_attrs && crate::schema::is_app_data_attr(name) => {
                    data_seen += 1;
                    value.len() <= crate::schema::MAX_DATA_ATTR_VALUE
                        && data_seen <= crate::schema::MAX_DATA_ATTRS
                }
                ("td" | "th", "colspan") => value
                    .trim()
                    .parse::<u32>()
                    .is_ok_and(|n| (1..=1000).contains(&n)),
                ("td" | "th", "rowspan") => value.trim().parse::<u32>().is_ok_and(|n| n <= 65534),
                ("p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6", "style") => {
                    style_is(value, &|k, v| {
                        k == "text-align"
                            && matches!(
                                v.to_ascii_lowercase().as_str(),
                                "left" | "center" | "right" | "justify"
                            )
                    })
                }
                ("ol", "start") => value.trim().parse::<i64>().is_ok(),
                ("span", "style") => style_is(value, &|k, v| {
                    matches!(k, "color" | "background-color") && is_safe_css_color(v)
                }),
                ("mark", "style") => style_is(value, &|k, v| {
                    k == "background-color" && is_safe_css_color(v)
                }),
                _ => false,
            };
            if !kept {
                return Some(DroppedAttr::Other);
            }
        }
        match tag {
            "a" if attr(attributes, "href").is_none() => Some(DroppedAttr::Other),
            "img" if attr(attributes, "src").is_none() => Some(DroppedAttr::Other),
            _ => None,
        }
    }
    /// Where a walk is: `in_task_list`, `nodes` are the children of a task
    /// list's `<ul>`; `in_table`, they are inside a `<table>`.
    #[derive(Clone, Copy)]
    struct At {
        in_task_list: bool,
        in_table: bool,
        img_data: bool,
    }
    fn walk(nodes: &[ParsedNode], at: At, schema: &Schema) -> Option<DroppedAttr> {
        nodes.iter().find_map(|n| match n {
            ParsedNode::Text(_) => None,
            ParsedNode::Element {
                tag,
                attributes,
                children,
                ..
            } => {
                let tag = tag.to_ascii_lowercase();
                if dropped_element(&tag, at.in_table) {
                    return Some(DroppedAttr::Other);
                }
                let inner = At {
                    in_task_list: tag == "ul" && is_task_list(attributes),
                    in_table: at.in_table || tag == "table",
                    ..at
                };
                element(&tag, attributes, at.in_task_list, at.img_data, schema)
                    .or_else(|| walk(children, inner, schema))
            }
        })
    }
    let mut parser = crate::serialize::html_tree::HtmlFragmentParser::new(html);
    parser.all_attributes = true;
    let at = At {
        in_task_list: false,
        in_table: false,
        img_data: img_data_attrs,
    };
    walk(&parser.parse(), at, schema)
}

/// Whether the import keeps element `tag` other than as the browser shows it
/// (#3507), which strict reading treats as a dropped attribute: a table part
/// (`<tr>`, `<td>`, `<th>`, `<thead>`, `<tbody>`, `<tfoot>`) outside any
/// `<table>`. The import makes such parts a table of their own; a browser
/// drops the stray tags and shows their content as text.
fn dropped_element(tag: &str, in_table: bool) -> bool {
    matches!(tag, "tr" | "td" | "th" | "thead" | "tbody" | "tfoot") && !in_table
}

/// The content of `html`'s links, for strict Markdown reading to check
/// that each arrived (#3507): for each `href` a safe `<a>` carries, what it
/// holds, in order — its text without HTML white space, and
/// [`LINKED_IMAGE`] for each `<img>` — as [`slice_from_html`] would put the
/// link mark on it, an inner link's `href` winning over an outer one's.
/// `None` when an `<a>` holds nothing a link mark could stay on (no text but
/// HTML white space, no image): its link would go, `href` and all.
///
/// What the schema then does with that content (a mark that excludes the
/// link, a code block that takes no marks) is not judged here: the caller
/// compares this with the link marks in what was read.
pub(crate) fn link_content(html: &str) -> Option<BTreeMap<String, String>> {
    fn walk(
        nodes: &[ParsedNode],
        href: Option<&str>,
        out: &mut BTreeMap<String, String>,
    ) -> Option<()> {
        for n in nodes {
            match n {
                ParsedNode::Text(t) => {
                    if let Some(h) = href {
                        let kept = t.chars().filter(|c| !is_html_white_space(*c));
                        out.entry(h.to_string()).or_default().extend(kept);
                    }
                }
                ParsedNode::Element {
                    tag,
                    attributes,
                    children,
                    ..
                } => {
                    let tag = tag.to_ascii_lowercase();
                    if tag == "img" {
                        if let Some(h) = href {
                            out.entry(h.to_string()).or_default().push(LINKED_IMAGE);
                        }
                        continue;
                    }
                    let own = (tag == "a")
                        .then(|| attr(attributes, "href"))
                        .flatten()
                        .filter(|h| is_safe_url(h, false));
                    if let Some(h) = own {
                        let mut inner = BTreeMap::new();
                        walk(children, Some(h), &mut inner)?;
                        if inner.get(h).is_none_or(String::is_empty) {
                            return None;
                        }
                        for (k, v) in inner {
                            out.entry(k).or_default().push_str(&v);
                        }
                    } else {
                        walk(children, href, out)?;
                    }
                }
            }
        }
        Some(())
    }
    let mut parser = crate::serialize::html_tree::HtmlFragmentParser::new(html);
    parser.all_attributes = true;
    let mut out = BTreeMap::new();
    walk(&parser.parse(), None, &mut out)?;
    Some(out)
}

/// What [`link_content`] writes for an image a link holds.
pub(crate) const LINKED_IMAGE: char = '\u{FFFC}';

/// HTML's white space (a no-break space is text the import keeps).
pub(crate) fn is_html_white_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}
