//! The `selectors` crate's view of the arena ([`Arena`](crate::depth::Arena)),
//! for matching a user sheet ([`user_sheet`](crate::user_sheet)).

use std::fmt;

use cssparser::ToCss;
use html5ever::{LocalName as Atom, Namespace, local_name, ns};
use precomputed_hash::PrecomputedHash;
use selectors::attr::{AttrSelectorOperation, CaseSensitivity, NamespaceConstraint};
use selectors::bloom::BloomFilter;
use selectors::context::MatchingContext;
use selectors::matching::ElementSelectorFlags;
use selectors::parser::{ParseRelative, SelectorParseErrorKind};
use selectors::{OpaqueElement, SelectorList};

use crate::depth::{Id, Kind, Node};

/// `selector`, a list of them, or why it doesn't parse.
pub(crate) fn parse(selector: &str) -> Result<SelectorList<Impl>, String> {
    let mut parser = cssparser::Parser::new(selector);
    SelectorList::parse(&SelectorParser, &mut parser, ParseRelative::No)
        .map_err(|e| format!("{:?}", e.kind))
}

/// A name (tag, attribute, class, id) as the `selectors` crate needs it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Name(Atom);

impl std::ops::Deref for Name {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Name {
    fn from(s: &str) -> Self {
        Self(Atom::from(s))
    }
}

impl ToCss for Name {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        dest.write_str(&self.0)
    }
}

impl PrecomputedHash for Name {
    fn precomputed_hash(&self) -> u32 {
        self.0.precomputed_hash()
    }
}

/// An attribute value in a selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Value(String);

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}

impl AsRef<str> for Value {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl ToCss for Value {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        cssparser::serialize_string(&self.0, dest)
    }
}

/// No pseudo-class beyond the structural ones the crate knows itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PseudoClass {}

impl ToCss for PseudoClass {
    fn to_css<W: fmt::Write>(&self, _dest: &mut W) -> fmt::Result {
        match *self {}
    }
}

impl selectors::parser::NonTSPseudoClass for PseudoClass {
    fn is_active_or_hover(&self) -> bool {
        match *self {}
    }
    fn is_user_action_state(&self) -> bool {
        match *self {}
    }
}

/// No pseudo-element: a document's elements are what is left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PseudoElement {}

impl ToCss for PseudoElement {
    fn to_css<W: fmt::Write>(&self, _dest: &mut W) -> fmt::Result {
        match *self {}
    }
}

impl selectors::parser::PseudoElement for PseudoElement {}

#[derive(Debug, Clone)]
pub(crate) struct Impl;

impl selectors::SelectorImpl for Impl {
    type ExtraMatchingData<'a> = std::marker::PhantomData<&'a ()>;
    type AttrValue = Value;
    type Identifier = Name;
    type LocalName = Name;
    type NamespaceUrl = Namespace;
    type NamespacePrefix = Name;
    type BorrowedNamespaceUrl = Namespace;
    type BorrowedLocalName = Name;
    type NonTSPseudoClass = PseudoClass;
    type PseudoElement = PseudoElement;
}

struct SelectorParser;

impl<'i> selectors::Parser<'i> for SelectorParser {
    type Impl = Impl;
    type Error = SelectorParseErrorKind;
}

/// An element of the arena.
#[derive(Clone, Copy)]
pub(crate) struct El<'a> {
    pub(crate) nodes: &'a [Node],
    pub(crate) index: &'a [usize],
    pub(crate) id: Id,
}

impl fmt::Debug for El<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "El({})", self.id)
    }
}

impl<'a> El<'a> {
    fn at(&self, id: Id) -> Option<Self> {
        matches!(self.nodes[id].kind, Kind::Element { .. }).then_some(Self { id, ..*self })
    }

    fn name(&self) -> &'a html5ever::QualName {
        match &self.nodes[self.id].kind {
            Kind::Element { name, .. } => name,
            _ => unreachable!("an El is an element"),
        }
    }

    fn attr(&self, local: &Atom) -> Option<&'a str> {
        match &self.nodes[self.id].kind {
            Kind::Element { attrs, .. } => attrs
                .iter()
                .find(|a| a.name.ns == ns!() && a.name.local == *local)
                .map(|a| a.value.as_ref()),
            _ => None,
        }
    }

    fn siblings(&self) -> &'a [Id] {
        match self.nodes[self.id].parent {
            Some(p) => &self.nodes[p].children,
            None => &[],
        }
    }
}

impl selectors::Element for El<'_> {
    type Impl = Impl;

    fn opaque(&self) -> OpaqueElement {
        OpaqueElement::new(&self.nodes[self.id])
    }

    fn parent_element(&self) -> Option<Self> {
        self.at(self.nodes[self.id].parent?)
    }

    fn parent_node_is_shadow_root(&self) -> bool {
        false
    }

    fn containing_shadow_host(&self) -> Option<Self> {
        None
    }

    fn is_pseudo_element(&self) -> bool {
        false
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        #[cfg(test)]
        crate::user_sheet::tests::SIBLING_STEPS.with(|s| s.set(s.get() + 1));
        let at = self.index[self.id];
        self.siblings()[..at].iter().rev().find_map(|&s| self.at(s))
    }

    fn next_sibling_element(&self) -> Option<Self> {
        let at = self.index[self.id];
        self.siblings()
            .get(at + 1..)?
            .iter()
            .find_map(|&s| self.at(s))
    }

    fn first_element_child(&self) -> Option<Self> {
        self.nodes[self.id]
            .children
            .iter()
            .find_map(|&c| self.at(c))
    }

    fn is_html_element_in_html_document(&self) -> bool {
        self.name().ns == ns!(html)
    }

    fn has_local_name(&self, name: &Name) -> bool {
        self.name().local == name.0
    }

    fn has_namespace(&self, ns: &Namespace) -> bool {
        self.name().ns == *ns
    }

    fn is_same_type(&self, other: &Self) -> bool {
        self.name() == other.name()
    }

    fn attr_matches(
        &self,
        ns: &NamespaceConstraint<&Namespace>,
        local: &Name,
        operation: &AttrSelectorOperation<&Value>,
    ) -> bool {
        let Kind::Element { attrs, .. } = &self.nodes[self.id].kind else {
            return false;
        };
        attrs.iter().any(|a| {
            a.name.local == local.0
                && match ns {
                    NamespaceConstraint::Any => true,
                    NamespaceConstraint::Specific(ns) => a.name.ns == **ns,
                }
                && operation.eval_str(&a.value)
        })
    }

    fn match_non_ts_pseudo_class(
        &self,
        pseudo: &PseudoClass,
        _context: &mut MatchingContext<'_, Impl>,
    ) -> bool {
        match *pseudo {}
    }

    fn match_pseudo_element(
        &self,
        pseudo: &PseudoElement,
        _context: &mut MatchingContext<'_, Impl>,
    ) -> bool {
        match *pseudo {}
    }

    fn apply_selector_flags(&self, _flags: ElementSelectorFlags) {}

    fn is_link(&self) -> bool {
        self.name().ns == ns!(html)
            && matches!(
                self.name().local,
                local_name!("a") | local_name!("area") | local_name!("link")
            )
            && self.attr(&local_name!("href")).is_some()
    }

    fn is_html_slot_element(&self) -> bool {
        false
    }

    fn has_id(&self, id: &Name, case: CaseSensitivity) -> bool {
        self.attr(&local_name!("id"))
            .is_some_and(|have| case.eq(have.as_bytes(), id.0.as_bytes()))
    }

    fn has_class(&self, name: &Name, case: CaseSensitivity) -> bool {
        self.attr(&local_name!("class")).is_some_and(|classes| {
            classes
                .split_ascii_whitespace()
                .any(|c| case.eq(c.as_bytes(), name.0.as_bytes()))
        })
    }

    fn has_custom_state(&self, _name: &Name) -> bool {
        false
    }

    fn imported_part(&self, _name: &Name) -> Option<Name> {
        None
    }

    fn is_part(&self, _name: &Name) -> bool {
        false
    }

    fn is_empty(&self) -> bool {
        self.nodes[self.id]
            .children
            .iter()
            .all(|&c| match &self.nodes[c].kind {
                Kind::Element { .. } => false,
                Kind::Text(t) => t.is_empty(),
                _ => true,
            })
    }

    fn is_root(&self) -> bool {
        self.nodes[self.id]
            .parent
            .is_some_and(|p| matches!(self.nodes[p].kind, Kind::Document))
    }

    fn add_element_unique_hashes(&self, _filter: &mut BloomFilter) -> bool {
        false
    }
}
