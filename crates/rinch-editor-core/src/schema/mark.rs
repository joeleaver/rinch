//! Mark types and specifications.

use super::node::AttrSpec;
use crate::model::Attrs;
use std::collections::BTreeMap;

// NOTE: the old dyn `Mark` trait was dropped in the rearchitecture (M0). The
// concrete `Mark` value type lives in `crate::model` (M1); the schema only deals
// in `MarkSpec` (the *specification* of a mark type), never a mark instance.

/// The attributes of a `<span>`, by name: what [`MarkSpan::write`] gives.
pub type SpanAttrs = Vec<(&'static str, String)>;

/// How a mark type of an app's own is shown and copied: as a `<span>` with the
/// attributes `write` gives, read back by `read` (ProseMirror's `toDOM` and
/// `parseDOM`). The editor's view, the copied HTML and `node_to_html` all write it, so
/// they agree. Function pointers, so a spec stays `Clone` and `Debug`.
///
/// Both ends see values nobody checked (a `DocNode`, a collaboration peer, a page's
/// markup), so both refuse what they do not know.
#[derive(Debug, Clone, Copy)]
pub struct MarkSpan {
    /// The attributes of the `<span>` for a mark with these attributes (`style` is the
    /// declarations as text), or `None` for a value that is not shown: its text is then
    /// written without the mark, which the document keeps. Values are escaped by the
    /// writer; that a `style` holds only the CSS meant is up to this function.
    pub write: fn(&Attrs) -> Option<SpanAttrs>,
    /// The mark a pasted or loaded `<span>` with these attributes (names lower-case)
    /// makes, or `None`. One without an attribute the type requires is no mark either.
    /// One `<span>` may make several marks.
    pub read: fn(&[(String, String)]) -> Option<Attrs>,
}

/// Specification for a mark type in the schema.
#[derive(Debug, Clone)]
pub struct MarkSpec {
    /// Mark name (e.g., "bold", "link")
    pub name: String,

    /// Mark attributes
    pub attrs: BTreeMap<String, AttrSpec>,

    /// Whether this mark spans across nodes
    pub spanning: bool,

    /// Whether the mark is **inherited at its end** (ProseMirror's
    /// `MarkSpec.inclusive`, default `true`). A caret sitting right after the last
    /// character of a run of an inclusive mark (`bold`) reports it, and a character
    /// typed there carries it. A non-inclusive mark (`link` in
    /// [`Schema::starter_kit`](super::Schema::starter_kit)) is not: at its end
    /// boundary [`ResolvedPos::marks`](crate::ResolvedPos::marks) leaves it out unless
    /// the content *after* the position carries a mark of the same type too, so text
    /// typed right after a link is plain — except at the seam of two different links,
    /// where it continues the first (a deliberate departure from ProseMirror; see
    /// `ResolvedPos::marks`). Inside the run a non-inclusive mark behaves like any
    /// other.
    pub inclusive: bool,

    /// Marks that this mark excludes (can't coexist with).
    /// None = excludes nothing.
    /// Some("") = excludes all other marks.
    /// Some("bold italic") = excludes specific marks (space-separated).
    /// A mark type with attributes that names itself here (or excludes all) can be on a
    /// text once only: adding it with other attributes replaces the one that is there. One
    /// that does not may be there several times, with other attributes each time
    /// ([`Self::may_repeat`]). The built-in `link`, `highlight` and `text_color` are on a
    /// text once without naming themselves.
    pub excludes: Option<String>,

    /// HTML tags to parse as this mark (e.g., ["strong", "b"])
    pub parse_html_tags: Vec<String>,

    /// How a mark type of an app's own is shown and copied. `None` for the marks this
    /// crate knows, and for one shown as the first of [`Self::parse_html_tags`].
    pub span: Option<MarkSpan>,
}

impl MarkSpec {
    /// Create a simple mark with no attrs.
    pub fn simple(name: &str) -> Self {
        Self {
            name: name.to_string(),
            attrs: BTreeMap::new(),
            spanning: true,
            inclusive: true,
            excludes: None,
            parse_html_tags: Vec::new(),
            span: None,
        }
    }

    /// Create a mark with attributes.
    pub fn with_attrs(name: &str, attrs: BTreeMap<String, AttrSpec>) -> Self {
        Self {
            name: name.to_string(),
            attrs,
            spanning: true,
            inclusive: true,
            excludes: None,
            parse_html_tags: Vec::new(),
            span: None,
        }
    }

    /// Create a new mark spec builder.
    pub fn builder(name: impl Into<String>) -> MarkSpecBuilder {
        MarkSpecBuilder::new(name)
    }

    /// Whether a text can carry several marks of this type at once, told apart by their
    /// attributes: two comments that overlap. So for a type of an app's own that has
    /// attributes and does not exclude itself ([`Self::excludes`]). Never for the
    /// built-in `link`, `highlight` and `text_color`, of which a text has the innermost.
    ///
    /// HTML, the marks typed text takes on and a shared document keep each of them.
    /// Changing the answer for a type that documents already hold changes how a shared
    /// document stores it, so every peer should run the same declaration.
    pub fn may_repeat(&self) -> bool {
        !self.attrs.is_empty()
            && !self.excludes_mark(&self.name)
            && !matches!(self.name.as_str(), "link" | "highlight" | "text_color")
    }

    /// Whether [`Self::excludes`] names the mark type `other`.
    /// [`MarkType::excludes`](crate::MarkType::excludes) also counts the type itself.
    pub fn excludes_mark(&self, other: &str) -> bool {
        match &self.excludes {
            None => false,
            Some(s) if s.is_empty() => true, // empty string = excludes all
            Some(s) => s.split_whitespace().any(|m| m == other),
        }
    }
}

/// Builder for mark specifications.
#[derive(Debug)]
pub struct MarkSpecBuilder {
    spec: MarkSpec,
}

impl MarkSpecBuilder {
    /// Create a new builder with the given mark name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            spec: MarkSpec::simple(&name.into()),
        }
    }

    /// Add an attribute.
    pub fn attr(mut self, name: impl Into<String>, attr: AttrSpec) -> Self {
        self.spec.attrs.insert(name.into(), attr);
        self
    }

    /// Set HTML tags that parse to this mark.
    pub fn parse_html(mut self, tags: Vec<String>) -> Self {
        self.spec.parse_html_tags = tags;
        self
    }

    /// Show and copy this mark as a `<span>` (see [`MarkSpan`]).
    pub fn span(mut self, span: MarkSpan) -> Self {
        self.spec.span = Some(span);
        self
    }

    /// Set the excludes expression.
    pub fn excludes(mut self, excludes: impl Into<String>) -> Self {
        self.spec.excludes = Some(excludes.into());
        self
    }

    /// Set whether this mark is inherited at its end boundary (see
    /// [`MarkSpec::inclusive`]; the default is `true`).
    pub fn inclusive(mut self, inclusive: bool) -> Self {
        self.spec.inclusive = inclusive;
        self
    }

    /// Set whether this mark spans across nodes.
    pub fn spanning(mut self, spanning: bool) -> Self {
        self.spec.spanning = spanning;
        self
    }

    /// Build the mark spec.
    pub fn build(self) -> MarkSpec {
        self.spec
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_mark_defaults() {
        let spec = MarkSpec::simple("bold");
        assert_eq!(spec.name, "bold");
        assert!(spec.attrs.is_empty());
        assert!(spec.spanning);
        assert!(
            spec.inclusive,
            "marks are inclusive unless a spec says otherwise"
        );
        assert!(spec.excludes.is_none());
    }

    #[test]
    fn with_attrs_constructor() {
        let mut attrs = BTreeMap::new();
        attrs.insert("href".to_string(), AttrSpec::required());
        attrs.insert("title".to_string(), AttrSpec::optional(""));
        let spec = MarkSpec::with_attrs("link", attrs);
        assert_eq!(spec.name, "link");
        assert_eq!(spec.attrs.len(), 2);
        assert!(spec.attrs["href"].required);
    }

    #[test]
    fn a_mark_with_attributes_that_does_not_exclude_itself_may_repeat() {
        let comment = || MarkSpec::builder("comment").attr("id", AttrSpec::required());
        assert!(comment().build().may_repeat());
        assert!(comment().excludes("code").build().may_repeat());
        assert!(!comment().excludes("code comment").build().may_repeat());
        assert!(!comment().excludes("").build().may_repeat());
        assert!(!MarkSpec::simple("comment").may_repeat());
        let kit = crate::Schema::starter_kit();
        for (name, spec) in &kit.marks {
            assert!(!spec.may_repeat(), "{name}");
        }
    }

    #[test]
    fn excludes_none_excludes_nothing() {
        let spec = MarkSpec::simple("bold");
        assert!(!spec.excludes_mark("italic"));
        assert!(!spec.excludes_mark("bold"));
    }

    #[test]
    fn excludes_empty_excludes_all() {
        let mut spec = MarkSpec::simple("code");
        spec.excludes = Some("".to_string());
        assert!(spec.excludes_mark("bold"));
        assert!(spec.excludes_mark("italic"));
        assert!(spec.excludes_mark("anything"));
    }

    #[test]
    fn excludes_specific_marks() {
        let mut spec = MarkSpec::simple("code");
        spec.excludes = Some("bold italic underline".to_string());
        assert!(spec.excludes_mark("bold"));
        assert!(spec.excludes_mark("italic"));
        assert!(spec.excludes_mark("underline"));
        assert!(!spec.excludes_mark("link"));
        assert!(!spec.excludes_mark("strike"));
    }

    #[test]
    fn builder_works() {
        let spec = MarkSpec::builder("link")
            .attr("href", AttrSpec::required())
            .attr("title", AttrSpec::optional(""))
            .parse_html(vec!["a".into()])
            .excludes("code")
            .build();

        assert_eq!(spec.name, "link");
        assert_eq!(spec.attrs.len(), 2);
        assert_eq!(spec.parse_html_tags, vec!["a"]);
        assert!(spec.excludes_mark("code"));
        assert!(!spec.excludes_mark("bold"));
        assert!(spec.inclusive);
        assert!(!MarkSpec::builder("link").inclusive(false).build().inclusive);
    }
}
