//! Interned node-type and mark-type handles.
//!
//! A [`NodeType`] / [`MarkType`] is a cheap, shared handle (an `Rc`) owned by the
//! [`Schema`](crate::Schema). Every `Node`/`Mark` of a given type holds a *clone*
//! of the same handle, so:
//!
//! - equality and hashing are pointer-identity (`Rc::ptr_eq`) — O(1), no string
//!   compare (amendment A12: the view diff leans on cheap type/`ptr_eq` checks);
//! - the type's spec and compiled [`ContentMatch`] are reachable from any node
//!   without a schema lookup.
//!
//! Handles from two *different* `Schema` instances are never equal, which is the
//! correct behavior — you cannot mix nodes across schemas.

use crate::EditorError;
use crate::model::{AttrValue, Attrs};
use crate::schema::content_match::ContentMatch;
use crate::schema::{AttrSpec, MarkSpec, NodeSpec};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// Validate and normalize the attribute set for a node/mark of the given spec from
/// a (possibly partial) set of `provided` attributes. For each attribute the type
/// *declares*:
///
/// - if `provided` carries it, keep that value;
/// - else if the spec has a default, **leave it absent**;
/// - else (a required attribute with no default) return
///   [`EditorError::SchemaValidation`].
///
/// Attributes present in `provided` but **not declared** by the spec are dropped
/// (PM behavior) — a node never carries undeclared attrs, which keeps the model,
/// equality, and serialization clean — except, when `data_attrs` is set (a node
/// whose spec opts in, [`NodeSpec::data_attrs`]), an app data attribute
/// ([`is_app_data_attr`](crate::schema::is_app_data_attr)) with a string value. The result is deterministic (keys ordered by
/// [`Attrs`]'s `BTreeMap`) and idempotent: `compute(compute(x)) == compute(x)`.
///
/// # Absent means unspecified
///
/// An optional attribute that was never set stays **absent** rather than being
/// materialized to its default. The default belongs to the presentation layer, not
/// to the stored document: the view resolves a missing `text_align` to left-aligned
/// and the HTML serializer omits it, exactly as CSS supplies an initial value
/// without writing it onto the element. Recording it in the data would assert an
/// intent the user never expressed, and would freeze today's default into documents
/// that outlive it.
///
/// This is also what makes the wire round-trip faithful. Filling here meant a
/// freshly built paragraph (`{}`) came back as `{indent: 0}` — equal in meaning,
/// unequal as a value, and identical under `Debug`, which made the mismatch
/// baffling to read. Adding nothing and removing nothing, `to_doc` → `node_from_doc`
/// is now lossless for both an unset attribute and one explicitly set to its
/// default value.
fn compute_attrs(
    specs: &BTreeMap<String, AttrSpec>,
    data_attrs: bool,
    provided: &Attrs,
    kind: &str,
    type_name: &str,
) -> Result<Attrs, EditorError> {
    if specs.is_empty() && !data_attrs {
        return Ok(Attrs::new());
    }
    let mut pairs: Vec<(Box<str>, AttrValue)> = Vec::with_capacity(specs.len());
    for (name, spec) in specs {
        if let Some(v) = provided.get(name) {
            pairs.push((name.as_str().into(), v.clone()));
        } else if spec.default.is_some() {
            // Optional and unset: leave it absent. Readers resolve the default at
            // the point of use, so storing it here would only add a second
            // representation of the same document.
        } else {
            return Err(EditorError::SchemaValidation(format!(
                "missing required attribute '{name}' on {kind} '{type_name}'"
            )));
        }
    }
    if data_attrs {
        for (name, value) in crate::schema::app_data_attrs(provided) {
            if !specs.contains_key(name) {
                pairs.push((name.into(), AttrValue::from(value)));
            }
        }
    }
    Ok(Attrs::from_iter(pairs))
}

struct NodeTypeInner {
    name: Box<str>,
    spec: NodeSpec,
    content_match: ContentMatch,
    inline_content: bool,
    is_text: bool,
}

/// A handle to a node type within a schema. Cheap to clone and compare.
#[derive(Clone)]
pub struct NodeType(Rc<NodeTypeInner>);

impl NodeType {
    /// `inline_content`: whether `content_match` accepts any inline type, which
    /// only the schema's whole set of types can tell.
    pub(crate) fn new(
        name: Box<str>,
        spec: NodeSpec,
        content_match: ContentMatch,
        inline_content: bool,
    ) -> Self {
        let is_text = &*name == "text";
        NodeType(Rc::new(NodeTypeInner {
            name,
            spec,
            content_match,
            inline_content,
            is_text,
        }))
    }

    /// The node-type name (e.g. `"paragraph"`).
    pub fn name(&self) -> &str {
        &self.0.name
    }

    /// The node-type specification.
    pub fn spec(&self) -> &NodeSpec {
        &self.0.spec
    }

    /// The compiled content expression for this type.
    pub fn content_match(&self) -> &ContentMatch {
        &self.0.content_match
    }

    /// True for the special `text` node type.
    pub fn is_text(&self) -> bool {
        self.0.is_text
    }

    /// True for inline node types (`text`, `image`, `hard_break`).
    pub fn is_inline(&self) -> bool {
        self.0.spec.inline
    }

    /// True for block-level node types.
    pub fn is_block(&self) -> bool {
        !self.0.spec.inline
    }

    /// True for atom node types (rendered as a single opaque unit: `hr`, `image`).
    pub fn is_atom(&self) -> bool {
        self.0.spec.atom
    }

    /// A leaf type permits no children. Defined (PM-faithfully) as "the content
    /// match accepts nothing", which makes it the single source of truth shared
    /// with `Node::node_size`: a type with an absent or empty content expression
    /// is a leaf (`text`, `hard_break`, `horizontal_rule`, `image`), one with a
    /// real content expression is not. It governs the node's position-space size.
    pub fn is_leaf(&self) -> bool {
        self.0.content_match.is_leaf()
    }

    /// The group this type belongs to (`"block"` / `"inline"`), if any.
    pub fn group(&self) -> Option<&str> {
        self.0.spec.group.as_deref()
    }

    /// Whether this type is *isolating* — a hard boundary that structural edits
    /// (lift/wrap/join/delete) must not cross. Table cells are isolating, so content
    /// can never be lifted out of them (which would tear the cell from its table).
    pub fn is_isolating(&self) -> bool {
        self.0.spec.isolating
    }

    /// Whether content of this type may be joined with content of `other` — true
    /// for identical types, or when their content expressions share at least one
    /// acceptable child type. Used by the replace algorithm when merging the open
    /// ancestors of two positions. Port of `NodeType.compatibleContent`.
    pub fn compatible_content(&self, other: &NodeType) -> bool {
        self == other || self.0.content_match.compatible(&other.0.content_match)
    }

    /// A *textblock* is a block-level type whose content is inline (paragraph,
    /// heading, code_block) — the unit that `set_block_type`, `wrap`, and `lift`
    /// operate over. Approximates ProseMirror's `isTextblock`
    /// (`isBlock && inlineContent`) via "accepts a text child".
    pub fn is_textblock(&self) -> bool {
        self.is_block() && self.0.content_match.accepts("text")
    }

    /// Whether this type holds inline content of any kind (PM's
    /// `inlineContent`): a textblock, and also a block of pictures only
    /// (`image*`), which takes no text.
    pub(crate) fn has_inline_content(&self) -> bool {
        self.0.inline_content
    }

    /// Whether content in a node of this type may carry `mark` (PM's
    /// `allowsMarkType`): the one question every place that offers, stores or
    /// types a mark asks of the parent.
    pub(crate) fn allows_mark_type(&self, mark: &MarkType) -> bool {
        self.spec().marks.allows(mark.name())
    }

    /// Fill defaults and validate required attributes for this node type, given a
    /// (possibly partial) `provided` attribute set. See `compute_attrs`. Used by
    /// serialization (M3) and, in M4, by `Step::apply`.
    pub fn compute_attrs(&self, provided: &Attrs) -> Result<Attrs, EditorError> {
        compute_attrs(
            &self.0.spec.attrs,
            self.0.spec.data_attrs,
            provided,
            "node",
            &self.0.name,
        )
    }
}

impl PartialEq for NodeType {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for NodeType {}
impl Hash for NodeType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (Rc::as_ptr(&self.0) as usize).hash(state);
    }
}
impl std::fmt::Debug for NodeType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NodeType({})", self.0.name)
    }
}

struct MarkTypeInner {
    name: Box<str>,
    spec: MarkSpec,
}

/// A handle to a mark type within a schema. Cheap to clone and compare.
#[derive(Clone)]
pub struct MarkType(Rc<MarkTypeInner>);

impl MarkType {
    pub(crate) fn new(name: Box<str>, spec: MarkSpec) -> Self {
        MarkType(Rc::new(MarkTypeInner { name, spec }))
    }

    /// The mark-type name (e.g. `"bold"`, `"link"`).
    pub fn name(&self) -> &str {
        &self.0.name
    }

    /// The mark-type specification.
    pub fn spec(&self) -> &MarkSpec {
        &self.0.spec
    }

    /// Whether this mark takes the place of marks of type `other`: those its spec
    /// [excludes](MarkSpec::excludes_mark), and those of its own type unless a text can
    /// have several of them ([`MarkSpec::may_repeat`]). So a link replaces a link though
    /// `link` does not name itself.
    pub fn excludes(&self, other: &str) -> bool {
        self.0.spec.excludes_mark(other) || (other == self.name() && !self.0.spec.may_repeat())
    }

    /// Fill defaults and validate required attributes for this mark type, given a
    /// (possibly partial) `provided` attribute set. See `compute_attrs`.
    pub fn compute_attrs(&self, provided: &Attrs) -> Result<Attrs, EditorError> {
        compute_attrs(&self.0.spec.attrs, false, provided, "mark", &self.0.name)
    }
}

impl PartialEq for MarkType {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for MarkType {}
impl Hash for MarkType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (Rc::as_ptr(&self.0) as usize).hash(state);
    }
}
impl std::fmt::Debug for MarkType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MarkType({})", self.0.name)
    }
}

#[cfg(test)]
mod tests {
    use crate::Schema;
    use crate::model::{AttrValue, Attrs};

    /// An optional attribute that was never set stays **absent** — the default is
    /// resolved by whoever reads it (the view, the serializers), not baked into the
    /// stored document. Keeping one representation is what makes the DocNode wire
    /// round-trip faithful.
    #[test]
    fn compute_attrs_leaves_unset_optionals_absent() {
        let s = Schema::starter_kit();
        // heading.level, task_item.checked and ordered_list.start all declare
        // defaults; none of them materialize when unset.
        let heading = s.node_type("heading").unwrap();
        let computed = heading.compute_attrs(&Attrs::new()).unwrap();
        assert_eq!(computed.get_int("level"), None);
        assert!(computed.is_empty(), "no optional default is materialized");

        assert_eq!(
            s.node_type("task_item")
                .unwrap()
                .compute_attrs(&Attrs::new())
                .unwrap()
                .get_bool("checked"),
            None
        );
        assert_eq!(
            s.node_type("ordered_list")
                .unwrap()
                .compute_attrs(&Attrs::new())
                .unwrap()
                .get_int("start"),
            None
        );
    }

    /// A value equal to the default is still a value: if a caller sets it, it is
    /// kept, so "explicitly default" and "unspecified" both survive a round-trip as
    /// themselves rather than collapsing together.
    #[test]
    fn compute_attrs_keeps_an_explicitly_default_value() {
        let s = Schema::starter_kit();
        let provided = Attrs::from_iter([("level", AttrValue::Int(1))]); // == the default
        let computed = s
            .node_type("heading")
            .unwrap()
            .compute_attrs(&provided)
            .unwrap();
        assert_eq!(computed.get_int("level"), Some(1));
    }

    #[test]
    fn compute_attrs_keeps_provided_over_default() {
        let s = Schema::starter_kit();
        let provided = Attrs::from_iter([("level", AttrValue::Int(3))]);
        let computed = s
            .node_type("heading")
            .unwrap()
            .compute_attrs(&provided)
            .unwrap();
        assert_eq!(computed.get_int("level"), Some(3));
    }

    #[test]
    fn compute_attrs_errors_on_missing_required() {
        let s = Schema::starter_kit();
        // image.src is required (no default)
        assert!(
            s.node_type("image")
                .unwrap()
                .compute_attrs(&Attrs::new())
                .is_err()
        );
        // link.href is required
        assert!(
            s.mark_type("link")
                .unwrap()
                .compute_attrs(&Attrs::new())
                .is_err()
        );
        // text_color.color is required
        assert!(
            s.mark_type("text_color")
                .unwrap()
                .compute_attrs(&Attrs::new())
                .is_err()
        );
    }

    #[test]
    fn compute_attrs_drops_undeclared_and_is_idempotent() {
        let s = Schema::starter_kit();
        let heading = s.node_type("heading").unwrap();
        // an undeclared attr is dropped; the declared one survives
        let provided = Attrs::from_iter([
            ("level", AttrValue::Int(2)),
            ("bogus", AttrValue::from("x")),
        ]);
        let once = heading.compute_attrs(&provided).unwrap();
        assert_eq!(once.get_int("level"), Some(2));
        assert_eq!(once.get("bogus"), None);
        // idempotent: computing again yields the same set
        let twice = heading.compute_attrs(&once).unwrap();
        assert_eq!(once, twice);
    }

    #[test]
    fn compute_attrs_empty_for_attrless_type() {
        let s = Schema::starter_kit();
        // blockquote declares no attrs → empty result even if junk is provided
        let provided = Attrs::from_iter([("junk", AttrValue::Bool(true))]);
        let computed = s
            .node_type("blockquote")
            .unwrap()
            .compute_attrs(&provided)
            .unwrap();
        assert!(computed.is_empty());
    }
}
