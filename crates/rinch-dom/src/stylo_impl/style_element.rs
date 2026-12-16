//! Stylo's `TElement` for [`RinchNode`]: the element side of the style
//! traversal (style data, declarations, snapshots, animations).

use std::sync::atomic::Ordering;

use style::applicable_declarations::ApplicableDeclarationBlock;
use style::context::SharedStyleContext;
use style::data::{ElementDataMut, ElementDataRef};
use style::dom::{LayoutIterator, NodeInfo, TElement, TNode};
use style::properties::{ComputedValues, PropertyDeclarationBlock};
use style::selector_parser::PseudoElement;
use style::servo_arc::{Arc, ArcBorrow};
use style::shared_lock::Locked;
use style::stylesheets::scope_rule::ImplicitScopeRoot;
use style::values::{AtomIdent, AtomString, GenericAtomIdent};
use style::{Atom, LocalName, Namespace};
use stylo_dom::ElementState;

use selectors::OpaqueElement;
use selectors::matching::ElementSelectorFlags;
use selectors::sink::Push;

use super::{
    BorrowedLocalName, BorrowedNamespaceUrl, RinchNode, element_state, intern_local_name,
    lang_tag_matches, resolve_lang,
};

/// Iterator over element children for Stylo traversal.
pub struct ChildrenIterator<'a> {
    parent: RinchNode<'a>,
    index: usize,
}

impl<'a> Iterator for ChildrenIterator<'a> {
    type Item = RinchNode<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let child_id = self.parent.node().children.get(self.index)?;
        self.index += 1;
        Some(self.parent.with(*child_id))
    }
}

impl<'a> TElement for RinchNode<'a> {
    type ConcreteNode = RinchNode<'a>;
    type TraversalChildrenIterator = ChildrenIterator<'a>;

    fn as_node(&self) -> Self::ConcreteNode {
        *self
    }

    fn implicit_scope_for_sheet_in_shadow_root(
        _opaque_host: OpaqueElement,
        _sheet_index: usize,
    ) -> Option<ImplicitScopeRoot> {
        // Shadow DOM not implemented
        None
    }

    fn traversal_children(&self) -> LayoutIterator<Self::TraversalChildrenIterator> {
        LayoutIterator(ChildrenIterator {
            parent: *self,
            index: 0,
        })
    }

    fn is_html_element(&self) -> bool {
        self.is_element()
    }

    fn is_mathml_element(&self) -> bool {
        false
    }

    fn is_svg_element(&self) -> bool {
        self.node().tag().map(|t| t == "svg").unwrap_or(false)
    }

    fn style_attribute(&self) -> Option<ArcBorrow<'_, Locked<PropertyDeclarationBlock>>> {
        self.node()
            .style_attribute_cache
            .as_ref()
            .map(|arc| arc.borrow_arc())
    }

    fn state(&self) -> ElementState {
        element_state(self.tree, self.id)
    }

    fn has_part_attr(&self) -> bool {
        false
    }

    fn exports_any_part(&self) -> bool {
        false
    }

    /// The interned `id`, or `None` — Stylo's key into the id bucket (#675).
    ///
    /// This is **not** the matcher. `SelectorMap::get_all_matching_rules`
    /// consults `self.id_hash` behind `if let Some(id) = rule_hash_target.id()`
    /// with no `else` branch, so a `None` here means an id-**bucketed** rule is
    /// never even offered to this element and [`Element::has_id`](selectors::Element::has_id) — the real
    /// predicate, correct all along — never runs for one. It does still run for
    /// an id on the ancestor side (`#a > p` is bucketed by `p`, offered anyway,
    /// and matched correctly even before #675), which is the asymmetry that hid
    /// the bug. `bloom.rs`'s `each_relevant_element_hash` and stylo's id
    /// invalidation read this too, and both are dormant in rinch.
    ///
    /// The return type is a reference, which is why `Node` stores the atom
    /// rather than interning per call the way [`Self::each_class`] does.
    fn id(&self) -> Option<&Atom> {
        self.node().id_atom()
    }

    fn each_class<F>(&self, mut callback: F)
    where
        F: FnMut(&AtomIdent),
    {
        if let Some(class_attr) = self.node().attributes().get("class") {
            for class in class_attr.split_ascii_whitespace() {
                let atom = Atom::from(class);
                callback(AtomIdent::cast(&atom));
            }
        }
    }

    fn each_attr_name<F>(&self, mut callback: F)
    where
        F: FnMut(&LocalName),
    {
        // The names are stored interned (`Attributes`), as the atom type
        // Stylo's `LocalName` wraps: handed out as they are, nothing interned
        // per call.
        for name in self.node().attributes().local_names() {
            callback(GenericAtomIdent::cast(name));
        }
    }

    fn has_dirty_descendants(&self) -> bool {
        self.node().style_dirty_descendants.get()
    }

    fn has_snapshot(&self) -> bool {
        self.node().has_snapshot
    }

    fn handled_snapshot(&self) -> bool {
        self.node().snapshot_handled.load(Ordering::SeqCst)
    }

    unsafe fn set_handled_snapshot(&self) {
        self.node().snapshot_handled.store(true, Ordering::SeqCst);
    }

    /// Stylo's invalidator marks the path from an invalidated element down to
    /// every invalidated descendant; `resolve_styles` follows it.
    unsafe fn set_dirty_descendants(&self) {
        self.node().style_dirty_descendants.set(true);
    }

    unsafe fn unset_dirty_descendants(&self) {
        self.node().style_dirty_descendants.set(false);
    }

    fn store_children_to_process(&self, _n: isize) {
        // Not needed for our single-threaded traversal
    }

    fn did_process_child(&self) -> isize {
        // Not needed for our single-threaded traversal
        0
    }

    unsafe fn ensure_data(&self) -> ElementDataMut<'_> {
        self.node().stylo_element_data.ensure()
    }

    unsafe fn clear_data(&self) {
        self.node().stylo_element_data.clear();
    }

    fn has_data(&self) -> bool {
        self.node().stylo_element_data.has_data()
    }

    fn borrow_data(&self) -> Option<ElementDataRef<'_>> {
        self.node().stylo_element_data.borrow()
    }

    fn mutate_data(&self) -> Option<ElementDataMut<'_>> {
        self.node().stylo_element_data.borrow_mut()
    }

    /// The value of an attribute, for CSS `attr()`, which stylo substitutes
    /// in the cascade (since 0.21, in any property). The cascade asking means
    /// this element's style or a `::before`/`::after` of it depends on its
    /// attributes, so the element is flagged for
    /// `invalidation::note_attribute_change` (`content_reads_attrs`).
    ///
    /// Rinch's attributes have no namespaces, so the namespace is not
    /// consulted (stylo 0.11's `AttributeProvider::get_attr` passed none).
    fn get_attr(&self, attr: &LocalName, _namespace: &Namespace) -> Option<String> {
        let node = self.node();
        node.content_reads_attrs.set(true);
        node.attributes()
            .get_by_local_name(&attr.0)
            .map(|v| v.to_string())
    }

    fn skip_item_display_fixup(&self) -> bool {
        false
    }

    fn may_have_animations(&self) -> bool {
        false // TODO: implement animations
    }

    fn has_animations(&self, _context: &SharedStyleContext) -> bool {
        false
    }

    fn has_css_animations(
        &self,
        _context: &SharedStyleContext,
        _pseudo_element: Option<PseudoElement>,
    ) -> bool {
        false
    }

    fn has_css_transitions(
        &self,
        _context: &SharedStyleContext,
        _pseudo_element: Option<PseudoElement>,
    ) -> bool {
        false
    }

    fn animation_rule(
        &self,
        _context: &SharedStyleContext,
    ) -> Option<Arc<Locked<PropertyDeclarationBlock>>> {
        None
    }

    fn transition_rule(
        &self,
        _context: &SharedStyleContext,
    ) -> Option<Arc<Locked<PropertyDeclarationBlock>>> {
        None
    }

    fn shadow_root(&self) -> Option<<Self::ConcreteNode as TNode>::ConcreteShadowRoot> {
        None
    }

    fn containing_shadow(&self) -> Option<<Self::ConcreteNode as TNode>::ConcreteShadowRoot> {
        None
    }

    /// `false` under a node whose styles are isolated (#2357,
    /// [`Node::style_isolated`](crate::node::Node::style_isolated)): Stylo's `RuleCollector` then collects only
    /// user-agent rules, presentational hints and the `style` attribute for
    /// this element (and its pseudo-elements), and its style-sharing cache
    /// and document-rule invalidation leave it out — the treatment a
    /// browser gives a shadow tree's contents against the document's
    /// sheets. The isolating node itself is not under itself. O(1): the
    /// style walk caches the answer ([`Node::under_isolated`](crate::node::Node::under_isolated)), and while
    /// the document has no isolated node at all
    /// ([`ElementCounts::isolated_nodes`](crate::ElementCounts::isolated_nodes)) the node is not even read.
    fn matches_user_and_content_rules(&self) -> bool {
        // No isolated node in the document: nothing to be under.
        if self.tree.counts.isolated_nodes == 0 {
            return true;
        }
        !self.node().under_isolated.get()
    }

    /// The resolved `lang` (#681): this element's own `lang` attribute, or
    /// the nearest ancestor's — see `resolve_lang`. Used by Stylo's
    /// invalidation wrapper (`element_wrapper.rs`'s `get_lang`), not by
    /// ordinary `:lang()` matching, which resolves inline in
    /// [`Self::match_non_ts_pseudo_class`](selectors::Element::match_non_ts_pseudo_class).
    fn lang_attr(&self) -> Option<style::selector_parser::AttrValue> {
        resolve_lang(self.tree, self.id).map(|lang| AtomString::from(lang.as_str()))
    }

    fn match_element_lang(
        &self,
        override_lang: Option<Option<style::selector_parser::AttrValue>>,
        value: &style::selector_parser::Lang,
    ) -> bool {
        let resolved = match override_lang {
            // `Some(None)`: the snapshot says this element and its chain
            // carried no `lang` at the snapshotted moment — nothing to match.
            Some(explicit) => explicit.map(|v| v.as_ref().to_owned()),
            None => resolve_lang(self.tree, self.id),
        };
        resolved.is_some_and(|lang| lang_tag_matches(&lang, value))
    }

    fn is_html_document_body_element(&self) -> bool {
        self.node().tag() == Some("body")
            && self
                .node()
                .parent
                .map(|p| self.tree.nodes[p].tag() == Some("html"))
                .unwrap_or(false)
    }

    fn synthesize_presentational_hints_for_legacy_attributes<V>(
        &self,
        _visited_handling: selectors::matching::VisitedHandlingMode,
        hints: &mut V,
    ) where
        V: Push<ApplicableDeclarationBlock>,
    {
        // What a cell's table maps onto it (`legacy_hints`), under its own.
        if matches!(self.node().tag(), Some("td" | "th"))
            && let Some(block) = self.table_cell_hints()
        {
            hints.push(ApplicableDeclarationBlock::from_declarations(
                block,
                style::rule_tree::CascadeLevel::new(style::rule_tree::CascadeOrigin::PresHints),
                style::stylesheets::layer_rule::LayerOrder::root(),
            ));
        }
        // A `dir=auto` element's direction, from its text (#2272): a hint, as
        // Chrome maps it, so an author `direction` beats it.
        if let Some(rtl) = crate::legacy_hints::auto_direction(&self.tree.nodes, self.id) {
            self.tree
                .dir_auto_seen
                .store(true, std::sync::atomic::Ordering::Relaxed);
            hints.push(ApplicableDeclarationBlock::from_declarations(
                self.shared_hint_block(if rtl {
                    "direction:rtl"
                } else {
                    "direction:ltr"
                }),
                style::rule_tree::CascadeLevel::new(style::rule_tree::CascadeOrigin::PresHints),
                style::stylesheets::layer_rule::LayerOrder::root(),
            ));
        }
        if let Some(block) = &self.node().presentational_hints {
            hints.push(ApplicableDeclarationBlock::from_declarations(
                block.clone(),
                style::rule_tree::CascadeLevel::new(style::rule_tree::CascadeOrigin::PresHints),
                style::stylesheets::layer_rule::LayerOrder::root(),
            ));
        }
    }

    fn local_name(&self) -> &BorrowedLocalName {
        // We need to return a reference to a static atom that lives long enough.
        // Cache common HTML tag names to avoid allocation.
        // For unknown tags, fall back to empty (will match via has_local_name).
        use std::sync::OnceLock;

        static EMPTY: OnceLock<BorrowedLocalName> = OnceLock::new();
        static DIV: OnceLock<BorrowedLocalName> = OnceLock::new();
        static SPAN: OnceLock<BorrowedLocalName> = OnceLock::new();
        static P: OnceLock<BorrowedLocalName> = OnceLock::new();
        static A: OnceLock<BorrowedLocalName> = OnceLock::new();
        static BODY: OnceLock<BorrowedLocalName> = OnceLock::new();
        static HTML: OnceLock<BorrowedLocalName> = OnceLock::new();
        static HEAD: OnceLock<BorrowedLocalName> = OnceLock::new();
        static H1: OnceLock<BorrowedLocalName> = OnceLock::new();
        static H2: OnceLock<BorrowedLocalName> = OnceLock::new();
        static H3: OnceLock<BorrowedLocalName> = OnceLock::new();
        static H4: OnceLock<BorrowedLocalName> = OnceLock::new();
        static H5: OnceLock<BorrowedLocalName> = OnceLock::new();
        static H6: OnceLock<BorrowedLocalName> = OnceLock::new();
        static UL: OnceLock<BorrowedLocalName> = OnceLock::new();
        static OL: OnceLock<BorrowedLocalName> = OnceLock::new();
        static LI: OnceLock<BorrowedLocalName> = OnceLock::new();
        static BUTTON: OnceLock<BorrowedLocalName> = OnceLock::new();
        static INPUT: OnceLock<BorrowedLocalName> = OnceLock::new();
        static TEXTAREA: OnceLock<BorrowedLocalName> = OnceLock::new();
        static IMG: OnceLock<BorrowedLocalName> = OnceLock::new();
        static FORM: OnceLock<BorrowedLocalName> = OnceLock::new();
        static TABLE: OnceLock<BorrowedLocalName> = OnceLock::new();
        static SECTION: OnceLock<BorrowedLocalName> = OnceLock::new();
        static ARTICLE: OnceLock<BorrowedLocalName> = OnceLock::new();
        static HEADER: OnceLock<BorrowedLocalName> = OnceLock::new();
        static FOOTER: OnceLock<BorrowedLocalName> = OnceLock::new();
        static MAIN: OnceLock<BorrowedLocalName> = OnceLock::new();
        static NAV: OnceLock<BorrowedLocalName> = OnceLock::new();
        static ASIDE: OnceLock<BorrowedLocalName> = OnceLock::new();
        static PRE: OnceLock<BorrowedLocalName> = OnceLock::new();
        static CODE: OnceLock<BorrowedLocalName> = OnceLock::new();
        static EM: OnceLock<BorrowedLocalName> = OnceLock::new();
        static STRONG: OnceLock<BorrowedLocalName> = OnceLock::new();
        static SELECT: OnceLock<BorrowedLocalName> = OnceLock::new();
        static LABEL: OnceLock<BorrowedLocalName> = OnceLock::new();
        static STYLE: OnceLock<BorrowedLocalName> = OnceLock::new();
        static SCRIPT: OnceLock<BorrowedLocalName> = OnceLock::new();
        static LINK: OnceLock<BorrowedLocalName> = OnceLock::new();
        static META: OnceLock<BorrowedLocalName> = OnceLock::new();
        static TITLE: OnceLock<BorrowedLocalName> = OnceLock::new();
        static SVG: OnceLock<BorrowedLocalName> = OnceLock::new();
        static PATH: OnceLock<BorrowedLocalName> = OnceLock::new();
        static BLOCKQUOTE: OnceLock<BorrowedLocalName> = OnceLock::new();
        static HR: OnceLock<BorrowedLocalName> = OnceLock::new();
        static BR: OnceLock<BorrowedLocalName> = OnceLock::new();
        static MARK: OnceLock<BorrowedLocalName> = OnceLock::new();
        static B: OnceLock<BorrowedLocalName> = OnceLock::new();
        static I: OnceLock<BorrowedLocalName> = OnceLock::new();
        static U: OnceLock<BorrowedLocalName> = OnceLock::new();
        static S: OnceLock<BorrowedLocalName> = OnceLock::new();
        static SUB: OnceLock<BorrowedLocalName> = OnceLock::new();
        static SUP: OnceLock<BorrowedLocalName> = OnceLock::new();
        static SMALL: OnceLock<BorrowedLocalName> = OnceLock::new();
        static ABBR: OnceLock<BorrowedLocalName> = OnceLock::new();
        static CITE: OnceLock<BorrowedLocalName> = OnceLock::new();
        static KBD: OnceLock<BorrowedLocalName> = OnceLock::new();
        static SAMP: OnceLock<BorrowedLocalName> = OnceLock::new();
        static VAR: OnceLock<BorrowedLocalName> = OnceLock::new();
        static Q: OnceLock<BorrowedLocalName> = OnceLock::new();
        static DFN: OnceLock<BorrowedLocalName> = OnceLock::new();
        static TIME: OnceLock<BorrowedLocalName> = OnceLock::new();
        static WBR: OnceLock<BorrowedLocalName> = OnceLock::new();
        static DEL: OnceLock<BorrowedLocalName> = OnceLock::new();
        static INS: OnceLock<BorrowedLocalName> = OnceLock::new();
        static TR: OnceLock<BorrowedLocalName> = OnceLock::new();
        static TD: OnceLock<BorrowedLocalName> = OnceLock::new();
        static TH: OnceLock<BorrowedLocalName> = OnceLock::new();
        static THEAD: OnceLock<BorrowedLocalName> = OnceLock::new();
        static TBODY: OnceLock<BorrowedLocalName> = OnceLock::new();
        static TFOOT: OnceLock<BorrowedLocalName> = OnceLock::new();
        static CAPTION: OnceLock<BorrowedLocalName> = OnceLock::new();

        match self.node().tag() {
            Some("div") => DIV.get_or_init(|| web_atoms::local_name!("div")),
            Some("span") => SPAN.get_or_init(|| web_atoms::local_name!("span")),
            Some("p") => P.get_or_init(|| web_atoms::local_name!("p")),
            Some("a") => A.get_or_init(|| web_atoms::local_name!("a")),
            Some("body") => BODY.get_or_init(|| web_atoms::local_name!("body")),
            Some("html") => HTML.get_or_init(|| web_atoms::local_name!("html")),
            Some("head") => HEAD.get_or_init(|| web_atoms::local_name!("head")),
            Some("h1") => H1.get_or_init(|| web_atoms::local_name!("h1")),
            Some("h2") => H2.get_or_init(|| web_atoms::local_name!("h2")),
            Some("h3") => H3.get_or_init(|| web_atoms::local_name!("h3")),
            Some("h4") => H4.get_or_init(|| web_atoms::local_name!("h4")),
            Some("h5") => H5.get_or_init(|| web_atoms::local_name!("h5")),
            Some("h6") => H6.get_or_init(|| web_atoms::local_name!("h6")),
            Some("ul") => UL.get_or_init(|| web_atoms::local_name!("ul")),
            Some("ol") => OL.get_or_init(|| web_atoms::local_name!("ol")),
            Some("li") => LI.get_or_init(|| web_atoms::local_name!("li")),
            Some("button") => BUTTON.get_or_init(|| web_atoms::local_name!("button")),
            Some("input") => INPUT.get_or_init(|| web_atoms::local_name!("input")),
            Some("textarea") => TEXTAREA.get_or_init(|| web_atoms::local_name!("textarea")),
            Some("img") => IMG.get_or_init(|| web_atoms::local_name!("img")),
            Some("form") => FORM.get_or_init(|| web_atoms::local_name!("form")),
            Some("table") => TABLE.get_or_init(|| web_atoms::local_name!("table")),
            Some("tr") => TR.get_or_init(|| web_atoms::local_name!("tr")),
            Some("td") => TD.get_or_init(|| web_atoms::local_name!("td")),
            Some("th") => TH.get_or_init(|| web_atoms::local_name!("th")),
            Some("thead") => THEAD.get_or_init(|| web_atoms::local_name!("thead")),
            Some("tbody") => TBODY.get_or_init(|| web_atoms::local_name!("tbody")),
            Some("tfoot") => TFOOT.get_or_init(|| web_atoms::local_name!("tfoot")),
            Some("caption") => CAPTION.get_or_init(|| web_atoms::local_name!("caption")),
            Some("section") => SECTION.get_or_init(|| web_atoms::local_name!("section")),
            Some("article") => ARTICLE.get_or_init(|| web_atoms::local_name!("article")),
            Some("header") => HEADER.get_or_init(|| web_atoms::local_name!("header")),
            Some("footer") => FOOTER.get_or_init(|| web_atoms::local_name!("footer")),
            Some("main") => MAIN.get_or_init(|| web_atoms::local_name!("main")),
            Some("nav") => NAV.get_or_init(|| web_atoms::local_name!("nav")),
            Some("aside") => ASIDE.get_or_init(|| web_atoms::local_name!("aside")),
            Some("pre") => PRE.get_or_init(|| web_atoms::local_name!("pre")),
            Some("code") => CODE.get_or_init(|| web_atoms::local_name!("code")),
            Some("em") => EM.get_or_init(|| web_atoms::local_name!("em")),
            Some("strong") => STRONG.get_or_init(|| web_atoms::local_name!("strong")),
            Some("select") => SELECT.get_or_init(|| web_atoms::local_name!("select")),
            Some("label") => LABEL.get_or_init(|| web_atoms::local_name!("label")),
            Some("style") => STYLE.get_or_init(|| web_atoms::local_name!("style")),
            Some("script") => SCRIPT.get_or_init(|| web_atoms::local_name!("script")),
            Some("link") => LINK.get_or_init(|| web_atoms::local_name!("link")),
            Some("meta") => META.get_or_init(|| web_atoms::local_name!("meta")),
            Some("title") => TITLE.get_or_init(|| web_atoms::local_name!("title")),
            Some("svg") => SVG.get_or_init(|| web_atoms::local_name!("svg")),
            Some("path") => PATH.get_or_init(|| web_atoms::local_name!("path")),
            Some("blockquote") => BLOCKQUOTE.get_or_init(|| web_atoms::local_name!("blockquote")),
            Some("hr") => HR.get_or_init(|| web_atoms::local_name!("hr")),
            Some("br") => BR.get_or_init(|| web_atoms::local_name!("br")),
            Some("mark") => MARK.get_or_init(|| web_atoms::local_name!("mark")),
            Some("b") => B.get_or_init(|| web_atoms::local_name!("b")),
            Some("i") => I.get_or_init(|| web_atoms::local_name!("i")),
            Some("u") => U.get_or_init(|| web_atoms::local_name!("u")),
            Some("s") => S.get_or_init(|| web_atoms::local_name!("s")),
            Some("sub") => SUB.get_or_init(|| web_atoms::local_name!("sub")),
            Some("sup") => SUP.get_or_init(|| web_atoms::local_name!("sup")),
            Some("small") => SMALL.get_or_init(|| web_atoms::local_name!("small")),
            Some("abbr") => ABBR.get_or_init(|| web_atoms::local_name!("abbr")),
            Some("cite") => CITE.get_or_init(|| web_atoms::local_name!("cite")),
            Some("kbd") => KBD.get_or_init(|| web_atoms::local_name!("kbd")),
            Some("samp") => SAMP.get_or_init(|| web_atoms::local_name!("samp")),
            Some("var") => VAR.get_or_init(|| web_atoms::local_name!("var")),
            Some("q") => Q.get_or_init(|| web_atoms::local_name!("q")),
            Some("dfn") => DFN.get_or_init(|| web_atoms::local_name!("dfn")),
            Some("time") => TIME.get_or_init(|| web_atoms::local_name!("time")),
            Some("wbr") => WBR.get_or_init(|| web_atoms::local_name!("wbr")),
            Some("del") => DEL.get_or_init(|| web_atoms::local_name!("del")),
            Some("ins") => INS.get_or_init(|| web_atoms::local_name!("ins")),
            // Any other tag: intern it dynamically so type selectors still match it.
            // The arms above are a lock-free fast path for common tags; without this
            // fallback, an unlisted tag (a custom element, a less common HTML tag)
            // would return the EMPTY atom and silently fail every tag selector.
            Some(other) => intern_local_name(other),
            None => EMPTY.get_or_init(|| web_atoms::local_name!("")),
        }
    }

    fn namespace(&self) -> &BorrowedNamespaceUrl {
        // HTML namespace
        static HTML_NS: std::sync::OnceLock<BorrowedNamespaceUrl> = std::sync::OnceLock::new();
        HTML_NS.get_or_init(|| web_atoms::namespace_url!("http://www.w3.org/1999/xhtml"))
    }

    fn query_container_size(
        &self,
        _display: &style::values::specified::Display,
    ) -> euclid::default::Size2D<Option<app_units::Au>> {
        // Container queries not implemented
        Default::default()
    }

    fn each_custom_state<F>(&self, _callback: F)
    where
        F: FnMut(&AtomIdent),
    {
        // Custom states not implemented
    }

    fn has_selector_flags(&self, flags: ElementSelectorFlags) -> bool {
        self.node().selector_flags.borrow().contains(flags)
    }

    fn relative_selector_search_direction(&self) -> ElementSelectorFlags {
        let flags = self.node().selector_flags.borrow();
        if flags.contains(ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR_SIBLING)
        {
            ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR_SIBLING
        } else if flags.contains(ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR)
        {
            ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR
        } else if flags.contains(ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_SIBLING) {
            ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_SIBLING
        } else {
            ElementSelectorFlags::empty()
        }
    }

    fn compute_layout_damage(
        _old: &ComputedValues,
        _new: &ComputedValues,
    ) -> style::selector_parser::RestyleDamage {
        // Return full damage for now - can optimize later
        style::selector_parser::RestyleDamage::all()
    }
}
