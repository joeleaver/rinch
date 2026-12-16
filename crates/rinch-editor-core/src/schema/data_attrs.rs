//! An app's `data-*` attributes on a node ([`NodeSpec::data_attrs`]).
//!
//! HTML gives every element *custom data attributes* for the page's own use:
//! `data-` followed by a name. A node whose schema opts in keeps any such
//! attribute an app sets on it, as a string, through every edit, copy and
//! paste (HTML), the durable [`DocNode`](crate::serialize) shape, collaboration
//! (one CRDT entry per attribute) and the view, which writes it on the node's
//! host element. The starter kit's `paragraph`, `heading`, `image` and `embed`
//! opt in, so an app can keep what it needs to find again — an annotation id, a
//! reference into its own store, the name of a style its stylesheet draws — on
//! the block or the picture itself. Markdown has no syntax for them, and
//! writes none (a table written as HTML keeps them).
//!
//! Only a **leaf** or a **textblock** type may opt in: those are the nodes HTML
//! writes as one element of their own.
//!
//! # A textblock's attributes through edits
//!
//! An app sets and removes them with
//! [`set_block_data_attr`](crate::commands::set_block_data_attr). They belong
//! to the block and are invisible to it: **no data attribute ever changes
//! what a document is made of.** Every split, join, fit and paste produces the
//! blocks it would produce without them; the attributes then follow the text.
//! The rules are what a browser's `contenteditable` does (measured in Chrome
//! 158), except where said.
//!
//! One rule holds for every edit: **attributes pass only between blocks of the
//! same element** (one node type, and for a heading one level). No split,
//! join, type change or paste puts one element's attributes on another.
//!
//! - **Enter** (and the block split a rule or a table is inserted at, inside a
//!   list item too) copies them to both blocks: at the end of a block, at its
//!   start and in its middle. A block of another element gets none: the
//!   paragraph Enter makes after a heading. An app chooses otherwise per
//!   attribute with [`DataAttrSplit`]. A raw [`Transform::split`] copies the
//!   markup and asks no policy.
//! - **Joining** two blocks (Backspace, Delete, deleting across a boundary,
//!   typing over one): the joined block keeps the first block's, unless none
//!   of the first block's text is left and some of the second's is. Then it
//!   has the second's if it is the same element as the second, and none if it
//!   is another (`<h2></h2>` and `<p data-b>cd</p>` join as `<h2>cd</h2>`):
//!   a join never gives a block another element's attributes. A browser keeps
//!   the first block's there too.
//! - **Changing block type** drops them when the element changes (paragraph to
//!   heading, one heading level to another, anything to a code block) and
//!   keeps them when it does not.
//! - **Wrapping and lifting** (lists, quotes) move the block, attributes and
//!   all.
//! - **Paste**: content pasted into a block's text joins it, and the block
//!   keeps its own. A pasted block that becomes a block of its own keeps its
//!   own. The text after the paste keeps the attributes of the block it was
//!   in, where it is still that element (a paste into the middle of a marked
//!   paragraph marks both pieces; they replace those of the pasted block that
//!   text joins). A block left holding only pasted text takes the pasted
//!   block's **where that is its element**: a marked `<p>` pasted on an empty
//!   `<h2>` gives the `<h2>` nothing, and neither does a pasted `<h3>`. Where
//!   the paste is that one block (over all of its text, or on an empty one), a
//!   pasted block with none, or of another element, leaves it what it had.
//!   Where it is the first of several, a pasted block of its element gives it
//!   exactly its own (none, when it has none), and one of another element
//!   leaves it what it had unless that went on with the text after the paste.
//!   A paste at a block's start that makes it another element (a pasted
//!   heading) leaves it the pasted block's. A paste over a range from a
//!   block's start into a later block of another element, which leaves the
//!   first block holding the pasted text and the text after the range,
//!   leaves it its own, as Chrome does (`<h2 data-id=k>` over `[abc</h2><p
//!   data-id=m>c]d` with `<p>1</p>` pasted is `<h2 data-id=k>1d</h2>`).
//!   Where the text after the range stays in a quote, list item or table
//!   cell the first block is not in, the first block keeps its own too,
//!   whatever the paste brings.
//!   A copy of all of one marked
//!   block's text carries the block. Lines of plain text pasted into a block
//!   are new text, placed as Enter places it
//!   ([`Transform::replace_range_with_lines`](crate::transform::Transform::replace_range_with_lines)):
//!   the pieces of one block follow [`DataAttrSplit`], and over two blocks the
//!   text left of the second keeps the second's.
//! - **Loading HTML** keeps an element's attributes on the one block it is; an
//!   element that holds blocks of its own gives them to none.
//!
//! [`Transform::split`]: crate::transform::Transform::split
//!
//! Every reader and writer asks [`is_app_data_attr`] which names are kept:
//!
//! - the name is a **valid custom data attribute** (HTML: `data-` and at least
//!   one character after it, XML-compatible, no ASCII uppercase —
//!   [`is_data_attr_name`]), of at most [`MAX_DATA_ATTR_NAME`] bytes;
//! - rinch does **not reserve** it ([`is_reserved_data_attr`]): the names its
//!   own view, shell and runtime read and write on elements (`data-pm-*`,
//!   `data-rid`, the `data-on…` event attributes, the shell's selection and
//!   caret state, …). A reserved name pasted in from HTML is markup rinch
//!   wrote, never an app's, and stamping one on a host element would change
//!   what rinch does with it (a pasted `data-tcm-item` made a press on the
//!   picture run a text-menu item). `tests/it/data_attr_ratchet.rs` scans every
//!   crate's sources for `"data-…"` literals and fails on one that is neither
//!   reserved nor on its list of names that are safe to carry.
//!
//! And [`kept_data_attrs`] bounds how many a node keeps: at most
//! [`MAX_DATA_ATTRS`] attributes, each value at most [`MAX_DATA_ATTR_VALUE`]
//! bytes. Past either bound the attribute is **dropped whole** (the first ones
//! are kept), never truncated: a value cut short would be a different value.
//! The bound is the model's: every node of an opted-in type is built through
//! `bound_node_data_attrs` (construction, an attribute step, a node
//! collaboration builds from a peer's update), so the document holds what the
//! HTML reader, attribute validation (`DocNode` load, `to_doc`), the HTML
//! writer and the view keep.
//!
//! [`NodeSpec::data_attrs`]: crate::schema::NodeSpec::data_attrs

use crate::model::{AttrValue, Attrs, Fragment, Node, NodeType};

/// What a split of a textblock (Enter) does with one app data attribute
/// ([the rules](self)). An app chooses by name with
/// [`DataAttrSplitPlugin`](crate::plugins::DataAttrSplitPlugin).
///
/// "Text" below is what the block held before the split. A block that is
/// another element than the one split (the paragraph after a heading) never
/// gets the attribute, whatever the choice.
///
/// | Enter | `Copy` | `CopyToText` | `Keep` |
/// |---|---|---|---|
/// | at the end | both | the old block; the new one is plain | the old block |
/// | at the start | both | the text; the empty block above is plain | the text |
/// | in the middle | both | both | the first half |
/// | in an empty block | both | the first | the first |
///
/// Lines of pasted plain text follow it as that many Enters would.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DataAttrSplit {
    /// Every block the split makes has it, as in a browser.
    #[default]
    Copy,
    /// Every block that holds some of the text has it; a new empty block does
    /// not. For a style an app names this way (a subtitle): Enter at its end
    /// starts a plain paragraph.
    CopyToText,
    /// One block has it: the one with the start of the text. For an id.
    Keep,
}

/// Whether `a` and `b` are written as the same HTML element: one node type,
/// and for a heading one level. What an app data attribute may pass between.
pub(crate) fn same_element(a: &Node, b: &Node) -> bool {
    a.node_type() == b.node_type() && level(a) == level(b)
}

/// The node's `level` attribute, or its type's default for it.
fn level(node: &Node) -> Option<&AttrValue> {
    node.attrs().get("level").or_else(|| {
        let spec = node.node_type().spec();
        spec.attrs.get("level")?.default.as_ref()
    })
}

/// Whether `a` and `b` have the same markup, app data attributes aside.
pub(crate) fn same_markup_but_data(a: &Node, b: &Node) -> bool {
    a.node_type() == b.node_type()
        && a.marks() == b.marks()
        && without_app_data(a) == without_app_data(b)
}

/// The most app data attributes one node keeps. Enough for an app's own ids
/// and flags; a page that stamps dozens (framework scoping attributes, lazy
/// loaders) is not what the document should store or every collaborator sync.
pub const MAX_DATA_ATTRS: usize = 32;

/// The longest value, in UTF-8 bytes, of an app data attribute a node keeps.
/// An id or a short reference fits; a base64 `data-src` placeholder does not.
pub const MAX_DATA_ATTR_VALUE: usize = 1024;

/// The longest name, in bytes, of an app data attribute (`data-` included).
pub const MAX_DATA_ATTR_NAME: usize = 64;

/// Name prefixes rinch reserves: the editor view's own markers (`data-pm-*`),
/// anything rinch names after itself (`data-rinch-*`), and the shell's
/// families of state attributes — the read-only text selection
/// (`data-text-sel*`), an input's caret and selection (`data-cursor-*`,
/// `data-selection-*`), the text context menu's rows (`data-tcm-*`) and
/// `SortableList`'s markers (`data-sortable-*`, read from a drag's hit up).
pub const RESERVED_DATA_ATTR_PREFIXES: &[&str] = &[
    "data-pm-",
    "data-rinch-",
    "data-text-sel",
    "data-cursor-",
    "data-selection-",
    "data-tcm-",
    "data-sortable-",
];

/// Whole names rinch reserves:
///
/// - the event attributes the runtime dispatches on (`data-rid`, and each
///   `data-on…` name `rsx!` writes — the exact names, so `data-one` or
///   `data-online` stay an app's);
/// - what the runtime reads on any element: focus and pointer handling
///   (`data-nofocus`, `data-disabled`, `data-trap-focus`, `data-backdrop`,
///   `data-scroll-lock-exempt`, `data-drag-window`, `data-drag-ghost`, read from
///   the drag source up), the node-graph canvas's
///   wheel opt-out (`data-graph-nowheel`, read on every element from the one
///   under the pointer up), compositing holes
///   (`data-viewport`, `data-viewport-ready`, `data-render-surface`,
///   `data-video-player`), an embed host's GPU texture (`data-host-texture`,
///   #2082), rinch-rtc's `MediaView` element (`data-rtc-view`:
///   the web backend finds its `<video>` by it and sets the track as its
///   `srcObject`), a press's block (`data-block-index`);
/// - state the shell writes on elements (`data-focused`, `data-preedit`, the
///   native `<select>` popup's `data-nsel-opt` / `data-selected` /
///   `data-highlighted`), and `rsx!`'s and components' runtime markers
///   (`data-fragment`, `data-theme-provider`, `data-rid-reactive`,
///   `data-user-rid`);
/// - the task-list markup the HTML reader reads on `<ul>` / `<li>` (TipTap's
///   `data-type` / `data-checked`).
pub const RESERVED_DATA_ATTRS: &[&str] = &[
    "data-rid",
    "data-oninput",
    "data-onchange",
    "data-onscroll",
    // Scroll snap events (#3694).
    "data-onscrollsnapchange",
    "data-onscrollsnapchanging",
    "data-onwheel",
    "data-onsubmit",
    "data-onfiledrop",
    "data-ondropfiles",
    "data-onfiledragenter",
    "data-onfiledragleave",
    "data-ondragstart",
    "data-ondragmove",
    "data-ondragend",
    "data-ondrop",
    "data-ondragenter",
    "data-ondragover",
    "data-ondragleave",
    "data-oncontextmenu",
    "data-ondblclick",
    // An element whose links are the app's to follow (rinch-html's
    // `HtmlView`): rinch-web cancels the browser's default on them.
    "data-claim-links",
    "data-onenter",
    "data-onleave",
    "data-onmousedown",
    "data-onmouseup",
    "data-onmousemove",
    "data-onkeydown",
    "data-onkeyup",
    // A box a window's input region counts (#2741).
    "data-input-region",
    // Element focus events (#2731).
    "data-onfocus",
    "data-onblur",
    "data-onfocusin",
    "data-onfocusout",
    // A picture's load failure (#2202/#2203).
    "data-onerror",
    "data-nofocus",
    "data-disabled",
    "data-trap-focus",
    "data-backdrop",
    "data-scroll-lock-exempt",
    "data-drag-window",
    "data-drag-ghost",
    "data-graph-nowheel",
    "data-viewport",
    "data-host-texture",
    "data-viewport-ready",
    "data-render-surface",
    "data-video-player",
    "data-rtc-view",
    "data-block-index",
    "data-focused",
    "data-preedit",
    "data-nsel-opt",
    "data-selected",
    "data-highlighted",
    "data-fragment",
    "data-theme-provider",
    "data-rid-reactive",
    "data-user-rid",
    "data-type",
    "data-checked",
];

/// Whether `name` is a valid HTML custom data attribute name: `data-`, then
/// at least one character, with no ASCII uppercase letter, and XML-compatible
/// (the XML `Name` production, without `:`).
pub fn is_data_attr_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("data-") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .chars()
            .all(|c| !c.is_ascii_uppercase() && is_xml_name_char(c))
}

/// XML 1.0 `NameChar`, without `:` (HTML's "XML-compatible").
fn is_xml_name_char(c: char) -> bool {
    matches!(c,
        'a'..='z' | 'A'..='Z' | '_' | '-' | '.' | '0'..='9'
        | '\u{B7}'
        | '\u{C0}'..='\u{D6}'
        | '\u{D8}'..='\u{F6}'
        | '\u{F8}'..='\u{37D}'
        | '\u{37F}'..='\u{1FFF}'
        | '\u{200C}'..='\u{200D}'
        | '\u{203F}'..='\u{2040}'
        | '\u{2070}'..='\u{218F}'
        | '\u{2C00}'..='\u{2FEF}'
        | '\u{3001}'..='\u{D7FF}'
        | '\u{F900}'..='\u{FDCF}'
        | '\u{FDF0}'..='\u{FFFD}'
        | '\u{10000}'..='\u{EFFFF}')
}

/// Whether rinch reserves the data attribute `name` for itself
/// ([`RESERVED_DATA_ATTRS`], [`RESERVED_DATA_ATTR_PREFIXES`]).
pub fn is_reserved_data_attr(name: &str) -> bool {
    RESERVED_DATA_ATTRS.contains(&name)
        || RESERVED_DATA_ATTR_PREFIXES
            .iter()
            .any(|p| name.starts_with(p))
}

/// Whether `name` is an attribute an opted-in node keeps for an app: a valid
/// custom data attribute name of at most [`MAX_DATA_ATTR_NAME`] bytes that
/// rinch does not reserve.
pub fn is_app_data_attr(name: &str) -> bool {
    name.len() <= MAX_DATA_ATTR_NAME && is_data_attr_name(name) && !is_reserved_data_attr(name)
}

/// The app data attributes of `pairs` a node keeps, in the order given: each
/// [`is_app_data_attr`] name the **first** time it appears (HTML keeps the
/// first of two attributes with one name), with a value of at most
/// [`MAX_DATA_ATTR_VALUE`] bytes, at most [`MAX_DATA_ATTRS`] of them. Anything
/// else is dropped whole.
pub fn kept_data_attrs<'a>(
    pairs: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> impl Iterator<Item = (&'a str, &'a str)> {
    let mut seen: Vec<&'a str> = Vec::new();
    pairs
        .into_iter()
        .filter(move |(name, value)| {
            if value.len() > MAX_DATA_ATTR_VALUE || !is_app_data_attr(name) || seen.contains(name) {
                return false;
            }
            seen.push(name);
            true
        })
        .take(MAX_DATA_ATTRS)
}

/// The app data attributes in `attrs` a node keeps ([`kept_data_attrs`] over
/// its string-valued attributes, in name order): what an opted-in node carries
/// out to HTML and to its host element.
pub fn app_data_attrs(attrs: &Attrs) -> impl Iterator<Item = (&str, &str)> {
    kept_data_attrs(attrs.iter().filter_map(|(k, v)| match v {
        AttrValue::Str(s) => Some((k, &**s)),
        _ => None,
    }))
}

/// The app data attributes `node` holds: those its type keeps for an app
/// ([`app_data_attrs`]), an attribute its spec declares by such a name aside
/// (that one is the schema's). None for a type that does not opt in.
pub(crate) fn node_app_data(node: &Node) -> impl Iterator<Item = (&str, &str)> {
    // Most blocks have no attributes at all, and an edit that joins two asks
    // this of both: the type's spec is a lookup by name, left out for them.
    let spec = (!node.attrs().is_empty())
        .then(|| node.node_type().spec())
        .filter(|spec| spec.data_attrs);
    spec.into_iter().flat_map(|spec| {
        app_data_attrs(node.attrs()).filter(|(name, _)| !spec.attrs.contains_key(*name))
    })
}

/// `attrs` less every app data attribute name.
pub(crate) fn without_data_attrs(attrs: &Attrs) -> Attrs {
    attrs.iter().fold(attrs.clone(), |kept, (name, _)| {
        if is_app_data_attr(name) {
            kept.without(name)
        } else {
            kept
        }
    })
}

/// `attrs`, for a node of type `typ` that takes `from`'s place: with every app
/// data attribute of `from` that `attrs` does not name, when that node is
/// still the same element ([`same_element`]) and keeps them. What a change of
/// block type carries over.
pub(crate) fn carry_app_data(typ: &NodeType, attrs: &Attrs, from: &Node) -> Attrs {
    let mut out = attrs.clone();
    let to = Node::new_branch(typ.clone(), attrs.clone(), Fragment::empty());
    if typ.spec().data_attrs && same_element(from, &to) {
        for (name, value) in node_app_data(from) {
            if out.get(name).is_none() {
                out = out.with(name, AttrValue::from(value));
            }
        }
    }
    out
}

/// `node`'s attributes without its app data attributes.
fn without_app_data(node: &Node) -> Attrs {
    node_app_data(node).fold(node.attrs().clone(), |attrs, (name, _)| attrs.without(name))
}

/// `attrs` as a node of a type with spec `spec` holds them: for a type that
/// keeps app data attributes, its `data-*` entries cut to [`kept_data_attrs`]
/// (a reserved, invalid, non-string, over-long or past-the-count one dropped),
/// every other entry untouched. The one boundary every node passes through
/// (construction, an attribute step, a rebind), so a node built by
/// `create_node`, by collaboration from a peer's update, or changed by a raw
/// `SetNodeAttrStep` holds what HTML, `DocNode` and the view keep. For any
/// other type, or when nothing is cut, `attrs` itself.
pub(crate) fn bound_node_data_attrs(spec: &crate::schema::NodeSpec, attrs: Attrs) -> Attrs {
    if !spec.data_attrs {
        return attrs;
    }
    let is_data = |k: &str| k.starts_with("data-") && !spec.attrs.contains_key(k);
    let keep: Option<Vec<Box<str>>> = {
        let data = attrs.iter().filter(|(k, _)| is_data(k)).count();
        if data == 0 {
            None
        } else {
            let kept: Vec<Box<str>> = app_data_attrs(&attrs)
                .filter(|(k, _)| is_data(k))
                .map(|(k, _)| Box::from(k))
                .collect();
            (kept.len() < data).then_some(kept)
        }
    };
    match keep {
        None => attrs,
        Some(kept) => Attrs::from_iter(
            attrs
                .iter()
                .filter(|(k, _)| !is_data(k) || kept.iter().any(|x| &**x == *k))
                .map(|(k, v)| (k, v.clone())),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_names_are_htmls() {
        for ok in [
            "data-ref",
            "data-annotation-id",
            "data-1",
            "data-a.b_c",
            "data-é",
            "data-\u{10000}",
            "data--",
        ] {
            assert!(is_data_attr_name(ok), "{ok}");
        }
        for bad in [
            "data-",
            "data",
            "ref",
            "data-Ref",
            "data-a:b",
            "data-a b",
            "data-a/b",
            "data-a=b",
            "data-a\"",
            "data-\u{0}",
            "Data-x",
            "data-×",
        ] {
            assert!(!is_data_attr_name(bad), "{bad}");
        }
    }

    /// The one exclusion list: every name and prefix in it is refused, and a
    /// name that merely starts like a reserved whole name is not.
    #[test]
    fn reserved_names_are_refused_and_only_those() {
        for name in RESERVED_DATA_ATTRS {
            assert!(is_data_attr_name(name), "{name} is a data attribute");
            assert!(!is_app_data_attr(name), "{name}");
        }
        for prefix in RESERVED_DATA_ATTR_PREFIXES {
            let name = format!("{prefix}x");
            assert!(is_data_attr_name(&name), "{name}");
            assert!(!is_app_data_attr(&name), "{name}");
        }
        for name in [
            "data-ridge",
            "data-types",
            "data-checked-at",
            "data-pmx",
            "data-o",
        ] {
            assert!(is_app_data_attr(name), "{name}");
        }
    }

    #[test]
    fn app_data_attrs_takes_string_app_data_attrs_only() {
        let attrs = Attrs::from_iter([
            ("src", AttrValue::from("a.png")),
            ("data-ref", AttrValue::from("r")),
            ("data-n", AttrValue::Int(1)),
            ("data-rid", AttrValue::from("1")),
        ]);
        assert_eq!(
            app_data_attrs(&attrs).collect::<Vec<_>>(),
            [("data-ref", "r")]
        );
    }

    /// The bounds drop whole attributes, the first ones are kept, and a
    /// repeated name keeps its first value.
    #[test]
    fn kept_data_attrs_bounds_count_value_and_name() {
        let names: Vec<String> = (0..40).map(|i| format!("data-k{i:02}")).collect();
        let kept: Vec<&str> = kept_data_attrs(names.iter().map(|n| (n.as_str(), "v")))
            .map(|(n, _)| n)
            .collect();
        assert_eq!(kept.len(), MAX_DATA_ATTRS);
        assert_eq!(kept[0], "data-k00");
        assert_eq!(kept[MAX_DATA_ATTRS - 1], "data-k31");

        let at = "x".repeat(MAX_DATA_ATTR_VALUE);
        let past = "x".repeat(MAX_DATA_ATTR_VALUE + 1);
        let long_name = format!("data-{}", "n".repeat(MAX_DATA_ATTR_NAME - 4));
        let kept: Vec<(&str, &str)> = kept_data_attrs([
            ("data-a", "first"),
            ("data-a", "second"),
            ("data-at", at.as_str()),
            ("data-past", past.as_str()),
            (long_name.as_str(), "v"),
            ("data-rid", "1"),
        ])
        .collect();
        assert_eq!(kept, [("data-a", "first"), ("data-at", at.as_str())]);
        // A name of exactly the bound is kept.
        let at_name = format!("data-{}", "n".repeat(MAX_DATA_ATTR_NAME - 5));
        assert!(is_app_data_attr(&at_name));
        assert!(!is_app_data_attr(&long_name));
    }
}
