//! Copy-out: the model written as HTML, and the DOM tag each node and mark
//! renders to.

use super::*;

/// Serialize a node (and its subtree) to HTML. A `doc` node emits its block
/// children with no wrapper; any other node emits its own element.
pub fn node_to_html(node: &Node) -> String {
    let mut out = String::new();
    if node.type_name() == "doc" {
        for child in node.content().children() {
            write_node(child, &mut out, Mode::EXPORT);
        }
    } else {
        write_node(node, &mut out, Mode::EXPORT);
    }
    out
}

/// [`node_to_html`] with no [`set_html_fallback`] markup: what Markdown writes
/// (an app's markup could hold a blank line, which ends an HTML block there).
#[cfg(feature = "markdown")]
pub(crate) fn node_to_html_bare(node: &Node) -> String {
    let mut out = String::new();
    write_node(node, &mut out, Mode::BARE);
    out
}

/// Serialize a [`Slice`]'s content to an HTML fragment — the clipboard copy-out.
///
/// The slice's open depths are **not** encoded in the markup; they are re-derived
/// on paste by [`slice_from_html`]. So a within-block copy
/// (whose `content` is the bare inline runs) round-trips back into a textblock, and
/// a multi-block copy emits its `<p>`/`<h1>`/… children directly. Content that
/// is nothing without the node it was in — list items, table rows — should be
/// cut with [`clipboard_slice`], which keeps that node.
///
/// An element that carries app data attributes ([`NodeSpec::data_attrs`]) is
/// marked as rinch's own with [`CLIPBOARD_MARK`], which is what makes the
/// default paste ([`slice_from_pasted_html`]) keep them; [`node_to_html`]
/// writes no mark.
///
/// [`NodeSpec::data_attrs`]: crate::schema::NodeSpec::data_attrs
pub fn slice_to_html(slice: &Slice) -> String {
    let mut out = String::new();
    for child in slice.content.children() {
        write_node(child, &mut out, Mode::CLIPBOARD);
    }
    out
}

/// The content of `doc` between `from` and `to` as it goes on the clipboard:
/// [`Node::slice`], and when that is content the document's top node does not
/// take — the items of a list, the rows or cells of a table — the nodes it
/// was in, as far out as it takes for the content to stand alone. A selection
/// inside a list is then that kind of list (`<ol start="3">`, a task list
/// with its checkboxes) wherever it is pasted.
///
/// Inline content (a selection inside one textblock) and blocks any container
/// takes (two paragraphs of a quote) are returned as they are. ProseMirror
/// keeps every ancestor and records them beside the markup; this keeps only
/// the ones the markup cannot do without, so that what another application
/// reads is not wrapped in structure the selection did not show.
pub fn clipboard_slice(doc: &Node, from: usize, to: usize) -> Result<Slice, EditorError> {
    let mut slice = doc.slice(from, to)?;
    if from == to {
        return Ok(slice);
    }
    let r_from = doc.resolve(Pos(from))?;
    // All of the text of one block that carries an app's data attributes: the
    // block goes along, so that pasted over an empty line it arrives as itself.
    let block = r_from.parent();
    if block.is_textblock()
        && r_from.parent_offset() == 0
        && to == from + block.content().size()
        && node_app_data(block).next().is_some()
    {
        let block = block.copy_with_content(slice.content);
        return Ok(Slice::new(Fragment::from_node(block), 1, 1));
    }
    let mut depth = r_from.shared_depth(Pos(to));
    while depth > 0
        && let Some(first) = slice.content.children().first()
        && !first.is_inline()
        && !doc.node_type().content_match().accepts(first.type_name())
    {
        let parent = r_from.node(depth).copy_with_content(slice.content.clone());
        slice = Slice::new(
            Fragment::from_node(parent),
            slice.open_start + 1,
            slice.open_end + 1,
        );
        depth -= 1;
    }
    Ok(slice)
}

/// How [`write_node`] writes.
#[derive(Clone, Copy)]
struct Mode {
    /// Mark an element that carries app data attributes with
    /// [`CLIPBOARD_MARK`] (the copy-out, [`slice_to_html`]).
    pub(in crate::serialize::html) clipboard: bool,
    /// Ask [`set_html_fallback`]'s callback for markup to put inside a block
    /// atom written as a `<div>` ([`writes_as_div`]).
    pub(in crate::serialize::html) fallback: bool,
}

impl Mode {
    const EXPORT: Mode = Mode {
        clipboard: false,
        fallback: true,
    };
    const CLIPBOARD: Mode = Mode {
        clipboard: true,
        fallback: true,
    };
    #[cfg(feature = "markdown")]
    const BARE: Mode = Mode {
        clipboard: false,
        fallback: false,
    };
}

fn write_node(node: &Node, out: &mut String, mode: Mode) {
    // Text node: escaped text wrapped in its marks (innermost = marks[0]).
    if let Some(text) = node.text() {
        let mut s = escape_text(text);
        for mark in node.marks() {
            s = wrap_mark(mark, &s);
        }
        out.push_str(&s);
        return;
    }
    // A block atom with no tag of its own (`embed`): a `<div>` naming it.
    if writes_as_div(node.node_type()) {
        out.push_str(&div_atom_element(node, mode));
        return;
    }
    // Leaf non-text node (atom: hr / image / hard_break) → void element, or —
    // an inline atom the export fallback answers for (a claimed image) — a
    // `<span>` naming it, holding the app's markup.
    if node.is_leaf() {
        let fallback = (mode.fallback && asks_fallback(node))
            .then(|| html_fallback_for(node))
            .flatten();
        let mut s = match fallback {
            Some(markup) => span_atom_element(node, mode.clipboard, &markup),
            None => void_element(node, mode.clipboard),
        };
        for mark in node.marks() {
            s = wrap_mark(mark, &s);
        }
        out.push_str(&s);
        return;
    }
    // Container element.
    let (mut open, close) = block_tags(node);
    if node.is_textblock() {
        push_block_data_attrs(&mut open, node, mode.clipboard);
    }
    out.push_str(&open);
    for child in node.content().children() {
        write_node(child, out, mode);
    }
    // A browser draws no line for a block's last `<br>` (the reader reads it
    // so too, #3096), so a textblock that ends in a hard break gets one more
    // `<br>` for the line after it, as a browser's own editor writes it:
    // `<p>a<br><br></p>` is `a` and an empty line, in rinch and anywhere.
    if needs_line_end_placeholder(node) {
        out.push_str("<br>");
    }
    out.push_str(&close);
}

/// The open/close tag pair for a container node — schema-derived, with the
/// attr-dependent specials handled explicitly.
pub(in crate::serialize::html) fn block_tags(node: &Node) -> (String, String) {
    match node.type_name() {
        "heading" => {
            let level = node.attrs().get_int("level").unwrap_or(1).clamp(1, 6);
            let align = align_style_attr(node);
            (format!("<h{level}{align}>"), format!("</h{level}>"))
        }
        "paragraph" => {
            let align = align_style_attr(node);
            (format!("<p{align}>"), "</p>".to_string())
        }
        "ordered_list" => {
            let start = node.attrs().get_int("start").unwrap_or(1);
            if start != 1 {
                (format!("<ol start=\"{start}\">"), "</ol>".to_string())
            } else {
                ("<ol>".to_string(), "</ol>".to_string())
            }
        }
        "code_block" => ("<pre>".to_string(), "</pre>".to_string()),
        // TipTap's markup for a task list, which the import reads back.
        "task_list" => (
            format!("<ul {TASK_TYPE}=\"{TASK_LIST}\">"),
            "</ul>".to_string(),
        ),
        "task_item" => {
            let checked = node.attrs().get_bool("checked").unwrap_or(false);
            (
                format!("<li {TASK_TYPE}=\"{TASK_ITEM}\" {TASK_CHECKED}=\"{checked}\">"),
                "</li>".to_string(),
            )
        }
        "table_cell" | "table_header_cell" => {
            let tag = primary_tag(node.node_type());
            let mut open = format!("<{tag}");
            // Clamped to what the import reads (Chrome's limits): a larger
            // span would read back clamped anyway.
            for (name, attr, max) in [("colspan", "colspan", 1000), ("rowspan", "rowspan", 65534)] {
                let n = node.attrs().get_int(attr).unwrap_or(1).min(max);
                if n > 1 {
                    open.push_str(&format!(" {name}=\"{n}\""));
                }
            }
            open.push('>');
            (open, format!("</{tag}>"))
        }
        _ => {
            let tag = primary_tag(node.node_type());
            (format!("<{tag}>"), format!("</{tag}>"))
        }
    }
}

/// A textblock's app data attributes, written inside its open tag `open`, with
/// [`CLIPBOARD_MARK`] beside them on the copy-out. Nothing for a block that
/// holds none.
fn push_block_data_attrs(open: &mut String, node: &Node, clipboard: bool) {
    let mut data = String::new();
    for (name, value) in node_app_data(node) {
        data.push_str(&format!(" {name}=\"{}\"", escape_attr(value)));
    }
    if data.is_empty() {
        return;
    }
    if clipboard {
        data.push_str(&format!(" {CLIPBOARD_MARK}=\"\""));
    }
    // A textblock's tag pair opens with one element's tag.
    if let Some(end) = open.find('>') {
        open.insert_str(end, &data);
    }
}

/// The attribute naming a task list (`<ul>`) or a task item (`<li>`), and
/// its values: TipTap's markup, which copy-out writes and paste-in reads.
pub(in crate::serialize) const TASK_TYPE: &str = "data-type";
pub(in crate::serialize::html) const TASK_LIST: &str = "taskList";
pub(in crate::serialize::html) const TASK_ITEM: &str = "taskItem";
/// A task item's `checked` attribute: `"true"` or `"false"`.
pub(in crate::serialize) const TASK_CHECKED: &str = "data-checked";

/// The ` style="text-align:…"` fragment for a textblock's `text_align` attribute,
/// or an empty string for an unset or unrecognized value. An explicit `left` is
/// written (#2210): it is a choice, which a `th` or an RTL reader must not undo.
/// Whitelisted to the four alignments so a hostile `text_align` from an untrusted
/// `DocNode` can never inject arbitrary CSS into the exported markup.
pub(in crate::serialize::html) fn align_style_attr(node: &Node) -> String {
    match node.attrs().get_str("text_align") {
        Some(a @ ("left" | "center" | "right" | "justify")) => format!(" style=\"text-align:{a}\""),
        _ => String::new(),
    }
}

/// A void/self-closing element (hr, img, br) with its declared string attrs,
/// an image's `width` when positive (clamped to [`IMAGE_MAX_WIDTH`]) and, for
/// a node whose spec keeps them ([`NodeSpec::data_attrs`]), the app data
/// attributes it keeps ([`app_data_attrs`], bounded) as themselves, an empty
/// one included — with [`CLIPBOARD_MARK`] beside them when `clipboard`. An
/// attribute the node carries that its spec neither declares nor keeps is not
/// written.
///
/// [`NodeSpec::data_attrs`]: crate::schema::NodeSpec::data_attrs
fn void_element(node: &Node, clipboard: bool) -> String {
    let tag = primary_tag(node.node_type());
    format!("<{tag}{}>", leaf_attributes(node, clipboard))
}

/// Whether the export fallback ([`set_html_fallback`]) is asked about leaf
/// `node` written as a void element: an inline atom that keeps app data
/// attributes (the starter kit's `image`) — what a node view can claim.
fn asks_fallback(node: &Node) -> bool {
    node.is_inline() && !node.is_text() && node.node_type().spec().data_attrs
}

/// An inline atom the export fallback answered `markup` for (a claimed image,
/// node views C): `<span data-pm-type="image" …>markup</span>`, carrying every
/// attribute its `<img>` would ([`void_element`]) and, on the copy-out, the
/// clipboard mark (always: the default paste reads the span as the atom only
/// beside it, as it reads an `embed`'s `<div>`). An `<img>` cannot hold
/// children, and what another application shows in the picture's place is the
/// app's markup, as the editor showed its component; rinch reads the span back
/// as the atom and ignores what is inside it ([`HtmlParser::span_atom`]).
pub(in crate::serialize::html) fn span_atom_element(
    node: &Node,
    clipboard: bool,
    markup: &str,
) -> String {
    let mut s = format!(
        "<span {PM_TYPE}=\"{}\"{}",
        escape_attr(node.type_name()),
        leaf_attributes(node, false)
    );
    if clipboard {
        s.push_str(&format!(" {CLIPBOARD_MARK}=\"\""));
    }
    s.push('>');
    s.push_str(markup);
    s.push_str("</span>");
    s
}

/// The attributes of a leaf's void element ([`void_element`]), each with its
/// leading space.
fn leaf_attributes(node: &Node, clipboard: bool) -> String {
    let image = node.type_name() == "image";
    let spec = node.node_type().spec();
    let data: Vec<&str> = if spec.data_attrs {
        app_data_attrs(node.attrs()).map(|(k, _)| k).collect()
    } else {
        Vec::new()
    };
    let mut s = String::new();
    for (k, v) in node.attrs().iter() {
        if image && k == "width" {
            if let Some(width) = v.as_int().filter(|w| *w > 0) {
                let width = width.min(IMAGE_MAX_WIDTH);
                s.push_str(&format!(" width=\"{width}\""));
            }
        } else if spec.attrs.contains_key(k) {
            if let Some(val) = v.as_str()
                && !val.is_empty()
            {
                s.push_str(&format!(" {k}=\"{}\"", escape_attr(val)));
            }
        } else if data.contains(&k)
            && let Some(val) = v.as_str()
        {
            s.push_str(&format!(" {k}=\"{}\"", escape_attr(val)));
        }
    }
    if clipboard && !data.is_empty() {
        s.push_str(&format!(" {CLIPBOARD_MARK}=\"\""));
    }
    s
}

/// The attribute rinch's clipboard copy-out ([`slice_to_html`]) puts on an
/// element that carries app data attributes: the default paste
/// ([`slice_from_pasted_html`]) keeps an element's data attributes only beside
/// it, so another application's (Slack's `data-stringify-type`, a framework's
/// `data-v-…`, a lazy loader's `data-src`) are not stored, synced and stamped.
/// The copy-out also puts it on every block atom written as a `<div>` (an
/// `embed`), data attributes or not, since the default paste reads such an
/// element as the atom only beside it. It is reserved (`data-rinch-*`), so it never reaches a document itself.
pub const CLIPBOARD_MARK: &str = "data-rinch-clip";

/// The attribute naming the node type of a block atom written as a `<div>`
/// ([`writes_as_div`]); the view writes it on every host element too.
pub(in crate::serialize) const PM_TYPE: &str = "data-pm-type";

/// Whether nodes of type `nt` are written as `<div data-pm-type="…">` and read
/// back from that element: a block-level leaf with no HTML tag of its own (the
/// starter kit's `embed`, or an app schema's own block atom). A tagless type
/// would otherwise be written as a bare `<div>`, which reads back as nothing.
pub(in crate::serialize) fn writes_as_div(nt: &NodeType) -> bool {
    nt.is_block() && nt.is_leaf() && nt.spec().parse_html_tags.is_empty()
}

/// A block atom written as a `<div>` ([`writes_as_div`]): its type in
/// [`PM_TYPE`], the app data attributes it keeps ([`app_data_attrs`], bounded),
/// [`CLIPBOARD_MARK`] on the copy-out (always: it is what makes the default
/// paste read the element as the atom), and inside it whatever
/// [`set_html_fallback`]'s callback gives for it (the reader ignores what is
/// inside). An attribute the spec declares is not written: the starter kit's
/// `embed` declares none.
fn div_atom_element(node: &Node, mode: Mode) -> String {
    let mut s = format!("<div {PM_TYPE}=\"{}\"", escape_attr(node.type_name()));
    if node.node_type().spec().data_attrs {
        for (k, v) in app_data_attrs(node.attrs()) {
            s.push_str(&format!(" {k}=\"{}\"", escape_attr(v)));
        }
    }
    // Always, data attributes or not: the default paste reads the element as
    // the atom only beside the mark ([`HtmlParser::div_atom`]).
    if mode.clipboard {
        s.push_str(&format!(" {CLIPBOARD_MARK}=\"\""));
    }
    s.push('>');
    if mode.fallback
        && let Some(markup) = html_fallback_for(node)
    {
        s.push_str(&markup);
    }
    s.push_str("</div>");
    s
}

/// The DOM element tag name a **non-text** node renders to — the schema's
/// `parse_html_tags`, with the attr-dependent specials (`heading` → `h{level}`,
/// `code_block` → `pre`). The desktop view (M5) uses this for its incremental
/// node→element projection, so the host tag is the *same* schema-derived table
/// copy-out HTML uses. Other attrs (`ordered_list.start`, `image.src/alt`) are set
/// by the view as element attributes, not encoded in the tag.
pub fn node_dom_tag(node: &Node) -> String {
    match node.type_name() {
        "heading" => {
            let level = node.attrs().get_int("level").unwrap_or(1).clamp(1, 6);
            format!("h{level}")
        }
        "code_block" => "pre".to_string(),
        _ => primary_tag(node.node_type()),
    }
}

/// The DOM element tag name a mark wraps its content in — the schema's
/// `parse_html_tags`, with the attr-bearing specials (`link` → `a`, `text_color`
/// → `span`, `highlight` → `mark`). `None` for a mark type with no HTML tag (it
/// renders without a wrapper — lossy by design, matching copy-out HTML). The
/// desktop view (M5) uses this for its incremental inline mark wrappers; the
/// attr-bearing marks set their own attributes (`href`, inline `style`).
pub fn mark_dom_tag(mark: &Mark) -> Option<String> {
    match mark.type_name() {
        "link" => Some("a".to_string()),
        "text_color" => Some("span".to_string()),
        "highlight" => Some("mark".to_string()),
        _ => match mark.typ.spec().span {
            Some(_) => mark_span_attrs(mark).map(|_| "span".to_string()),
            None => mark.typ.spec().parse_html_tags.first().cloned(),
        },
    }
}

/// The opening `<span>` of an app's own mark, its attributes escaped.
pub(in crate::serialize) fn span_tag(attrs: &[(&'static str, String)]) -> String {
    let attrs: String = attrs
        .iter()
        .map(|(name, value)| format!(" {name}=\"{}\"", escape_attr(value)))
        .collect();
    format!("<span{attrs}>")
}

/// The attributes of the `<span>` an app's own mark is shown as
/// ([`MarkSpan::write`](crate::schema::MarkSpan::write)); `None` for a mark that is not
/// shown so, or whose value the app does not show.
pub fn mark_span_attrs(mark: &Mark) -> Option<Vec<(&'static str, String)>> {
    (mark.typ.spec().span?.write)(&mark.attrs)
}

/// The HTML tag a node type serializes to: its first `parse_html_tags` entry, or
/// a group-based fallback (`div` for blocks, `span` otherwise) for types with no
/// declared tags (e.g. `task_list`, whose copy-out [`block_tags`] writes as a
/// `<ul>` itself). HTML is lossy here by design; DocNode is not.
fn primary_tag(nt: &NodeType) -> String {
    if let Some(tag) = nt.spec().parse_html_tags.first() {
        return tag.clone();
    }
    if nt.is_block() {
        "div".to_string()
    } else {
        "span".to_string()
    }
}

/// Wrap `inner` in the HTML for `mark`. Schema-derived for simple marks; explicit
/// for the attr-bearing ones (`link`, `text_color`, `highlight`).
pub(in crate::serialize::html) fn wrap_mark(mark: &Mark, inner: &str) -> String {
    match mark.type_name() {
        "link" => {
            let href = mark.attrs.get_str("href").unwrap_or("");
            let mut s = format!("<a href=\"{}\"", escape_attr(href));
            if let Some(t) = mark.attrs.get_str("title")
                && !t.is_empty()
            {
                s.push_str(&format!(" title=\"{}\"", escape_attr(t)));
            }
            if let Some(tg) = mark.attrs.get_str("target")
                && !tg.is_empty()
            {
                s.push_str(&format!(" target=\"{}\"", escape_attr(tg)));
                // Guard against reverse-tabnabbing on HTML export.
                if tg != "_self" {
                    s.push_str(" rel=\"noopener noreferrer\"");
                }
            }
            s.push_str(&format!(">{inner}</a>"));
            s
        }
        // A colour is written only when `is_safe_css_color` accepts it, the
        // check the HTML import applies: the attribute can arrive unchecked (a
        // `DocNode`, a collaboration peer), and escaping keeps it inside the
        // attribute but not out of the CSS (`red;background:url(…)`).
        "text_color" => {
            let color = mark.attrs.get_str("color").unwrap_or("").trim();
            if !is_safe_css_color(color) {
                return inner.to_string();
            }
            format!(
                "<span style=\"color:{}\">{}</span>",
                escape_attr(color),
                inner
            )
        }
        "highlight" => {
            let color = mark.attrs.get_str("color").unwrap_or("").trim();
            if !is_safe_css_color(color) {
                format!("<mark>{inner}</mark>")
            } else {
                format!(
                    "<mark style=\"background-color:{}\">{}</mark>",
                    escape_attr(color),
                    inner
                )
            }
        }
        _ if mark.typ.spec().span.is_some() => match mark_span_attrs(mark) {
            Some(attrs) => format!("{}{inner}</span>", span_tag(&attrs)),
            None => inner.to_string(),
        },
        _ => match mark.typ.spec().parse_html_tags.first() {
            Some(tag) => format!("<{tag}>{inner}</{tag}>"),
            None => inner.to_string(),
        },
    }
}

/// Escape text content (`&`, `<`, `>`).
fn escape_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Escape a double-quoted attribute value.
fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
