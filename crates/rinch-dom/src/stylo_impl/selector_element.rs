//! `selectors::Element` for [`RinchNode`]: what selector matching asks of an
//! element.

use style::dom::{TElement, TNode};
use style::selector_parser::{NonTSPseudoClass, PseudoElement, SelectorImpl};
use style::values::{AtomIdent, AtomString};
use style::{Atom, LocalName, Namespace};

use selectors::attr::{AttrSelectorOperation, NamespaceConstraint};
use selectors::matching::{ElementSelectorFlags, MatchingContext};
use selectors::{Element, OpaqueElement};

use crate::node::NodeKind;

use super::{
    BorrowedLocalName, BorrowedNamespaceUrl, RinchNode, is_matchable_element, lang_tag_matches,
    node_is_empty, resolve_lang,
};

impl<'a> Element for RinchNode<'a> {
    type Impl = SelectorImpl;

    fn opaque(&self) -> OpaqueElement {
        use std::ptr::NonNull;
        // Use node ID + 1 to avoid null pointer
        let non_null = NonNull::new((self.id + 1) as *mut ()).unwrap();
        OpaqueElement::from_non_null_ptr(non_null)
    }

    fn parent_element(&self) -> Option<Self> {
        TElement::traversal_parent(self)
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

    /// The previous sibling that is an element — and not a generated
    /// `::before` / `::after` / list-marker box. rinch keeps those in the
    /// child list, but they are not children for selector matching:
    /// `:nth-child`, `:first-child` and `+` count element children only
    /// (Selectors 4 §14). Counting them made an element's index depend on
    /// whether its parent's generated content existed yet — and change,
    /// unrestyled, when it appeared.
    fn prev_sibling_element(&self) -> Option<Self> {
        self.prev_sibling_element_at(self.index_in_parent()?)
    }

    fn next_sibling_element(&self) -> Option<Self> {
        self.next_sibling_element_at(self.index_in_parent()?)
    }

    fn first_element_child(&self) -> Option<Self> {
        self.node()
            .children
            .iter()
            .find(|&&id| is_matchable_element(&self.tree.nodes[id]))
            .map(|&id| self.with(id))
    }

    /// Used by the selectors crate to decide whether a type selector matches
    /// its local name ASCII case-insensitively (HTML) or exactly (#683).
    ///
    /// rinch carries no element namespace — every node hands Stylo the XHTML
    /// namespace (see [`Self::namespace`]) — so this answers from the tag
    /// name instead, the same move `attr_name::is_svg_content_tag` makes for
    /// the sibling question of attribute-name folding (#688): an element
    /// whose tag is one of SVG's own (`svg`, `linearGradient`, `clipPath`,
    /// …) is not an HTML element in an HTML document, whatever its ancestry,
    /// so a type selector against it is compared with the author's exact
    /// spelling. The four tags that collide with HTML (`a`, `script`,
    /// `style`, `title`) stay HTML — same four, same reasoning, see that
    /// function's doc.
    fn is_html_element_in_html_document(&self) -> bool {
        !self
            .node()
            .tag()
            .is_some_and(crate::attr_name::is_svg_content_tag)
    }

    fn has_local_name(&self, local_name: &BorrowedLocalName) -> bool {
        self.node()
            .tag()
            .map(|tag| tag == AsRef::<str>::as_ref(local_name))
            .unwrap_or(false)
    }

    fn has_namespace(&self, _ns: &BorrowedNamespaceUrl) -> bool {
        // We only support HTML namespace
        true
    }

    fn is_same_type(&self, other: &Self) -> bool {
        self.node().tag() == other.node().tag()
    }

    fn attr_matches(
        &self,
        _ns: &NamespaceConstraint<&Namespace>,
        local_name: &LocalName,
        operation: &AttrSelectorOperation<&AtomString>,
    ) -> bool {
        let Some(attr_value) = self.node().attributes().get_by_local_name(&local_name.0) else {
            return false;
        };
        // The selectors crate's own evaluator: the same one Stylo's
        // invalidation snapshots use (`ServoElementSnapshot::attr_matches` →
        // `AttrValue::eval_selector`), so an element and its snapshot can
        // never disagree about what an attribute selector means — and it
        // honours the `[attr=v i]` / `[attr=v s]` case flags, which a
        // hand-rolled comparison used to drop.
        operation.eval_str(attr_value)
    }

    fn match_non_ts_pseudo_class(
        &self,
        pseudo_class: &NonTSPseudoClass,
        _context: &mut MatchingContext<Self::Impl>,
    ) -> bool {
        match *pseudo_class {
            NonTSPseudoClass::Hover => {
                if !crate::query::querying() {
                    self.node().hover_sensitive.set(true);
                }
                self.node().is_hovered
            }
            NonTSPseudoClass::Active => {
                if !crate::query::querying() {
                    self.node().active_sensitive.set(true);
                }
                self.node().is_active
            }
            NonTSPseudoClass::Focus => {
                if !crate::query::querying() {
                    self.node().focus_sensitive.set(true);
                }
                self.node().is_focused
            }
            NonTSPseudoClass::FocusVisible => {
                // Shares `focus_sensitive`: the flag only ever changes on the
                // (gaining/losing) focused node, so focus-change invalidation
                // covers :focus-visible rules too. A write of `type` or
                // `contenteditable` that changes it on the focused node is
                // snapshotted as a state attribute (#3758).
                if !crate::query::querying() {
                    self.node().focus_sensitive.set(true);
                }
                crate::node::matches_focus_visible(self.tree, self.id)
            }
            // `:enabled` / `:disabled` (issue #429). These answered a
            // hardcoded `true`/`false`, so `button:disabled { ... }` matched
            // nothing at all however the element was marked, while `:enabled`
            // matched everything — including a disabled control and a `<div>`.
            // Components papered over it with a `--disabled` modifier class
            // written beside the attribute, which is why it went unnoticed.
            //
            // The state is read from the attribute rather than from
            // `ElementState::DISABLED`, because Stylo does not gate these on
            // the bitflag: neither is in `RARE_PSEUDO_CLASS_STATES`, so the
            // selector is always reached and this predicate is the whole
            // answer. Invalidation needs no `*_sensitive` flag either (unlike
            // hover/focus, which change without an attribute write) —
            // `set_attribute` already re-resolves the node and its subtree,
            // which is exactly what a `<fieldset disabled>` toggle needs.
            //
            // Narrower than the focus machinery's rule on purpose: HTML
            // defines both pseudo-classes over form controls only, so a
            // `<div data-disabled>` — which rinch *does* remove from the Tab
            // order — must not style as disabled, or desktop would paint what
            // a real browser (and therefore `rinch-web`) leaves alone.
            NonTSPseudoClass::Enabled => {
                crate::node::tag_is_disableable(self.node().tag())
                    && !crate::node::node_is_disabled_in_tree(self.tree, self.id)
            }
            NonTSPseudoClass::Disabled => {
                crate::node::tag_is_disableable(self.node().tag())
                    && crate::node::node_is_disabled_in_tree(self.tree, self.id)
            }
            NonTSPseudoClass::Checked => {
                // Check for checked attribute on input/checkbox
                self.node()
                    .attributes()
                    .get("checked")
                    .map(|_| true)
                    .unwrap_or(false)
            }
            NonTSPseudoClass::AnyLink | NonTSPseudoClass::Link => {
                // Is this an <a> or <area> with href?
                self.node()
                    .tag()
                    .map(|tag| {
                        (tag == "a" || tag == "area")
                            && self.node().attributes().contains_key("href")
                    })
                    .unwrap_or(false)
            }
            NonTSPseudoClass::Visited => false, // We don't track visited links

            // #681. `:required`/`:optional`, `:read-only`/`:read-write` and
            // `:placeholder-shown` are plain attribute-derived predicates,
            // same shape as `:enabled`/`:disabled` above (#429) — narrower
            // than the full CSS definition on purpose; see
            // `node::tag_supports_required` / `node::tag_is_readonly_capable`
            // for the exact scope this leaves out. They are ALSO fed into
            // `element_state` below (as `ElementState::REQUIRED` etc.), so
            // Stylo's own invalidation maps see the dependency and restyle
            // precisely — self, descendants or later siblings — whenever a
            // `required`/`readonly`/`placeholder`/`value` write flips one,
            // exactly the mechanism `:checked` already rides.
            NonTSPseudoClass::Required => crate::node::node_is_required(self.node()),
            NonTSPseudoClass::Optional => crate::node::node_is_optional(self.node()),
            NonTSPseudoClass::ReadOnly => crate::node::node_is_read_only(self.node()),
            NonTSPseudoClass::ReadWrite => crate::node::node_is_read_write(self.node()),
            NonTSPseudoClass::PlaceholderShown => {
                crate::node::node_is_placeholder_shown(self.node())
            }

            // `:defined` (#681): rinch has no custom-element registry, so
            // every element rinch can build is defined — there is no
            // "unresolved" state to answer `false` for. Constant, so no
            // invalidation is needed (nothing can ever flip it).
            NonTSPseudoClass::Defined => true,

            // `:focus-within` is NOT implemented (#681, left open). A first
            // attempt propagated an eager `is_focus_within` bit to the
            // focused node's ancestors on every `update_focus`, the same
            // chain-walk `update_active` does for `:active` — but
            // `style_invalidation_twin_tests/`'s random-mutation oracle
            // (`.a:focus-within { --r32: 1; }`, already in its battery)
            // caught it diverging from a fresh rebuild whenever a `Move`
            // relocated a subtree while focus lived elsewhere: nothing
            // re-derives the eagerly-set bit when the TREE changes, only
            // when FOCUS changes, so a moved ancestor can carry a stale
            // answer. Reverted rather than shipped broken; see the issue for
            // the fix sketch (either re-derive on every structural verb while
            // some node is focused, or answer dynamically from
            // `self.tree.interaction.focused_node` and ensure invalidation reaches
            // whatever moved).

            // `:lang()` (#681). `lang_attr`/`match_element_lang` below exist
            // for Stylo's invalidation wrapper; ordinary matching (this
            // function) never goes through them and resolves inline instead.
            NonTSPseudoClass::Lang(ref lang) => resolve_lang(self.tree, self.id)
                .is_some_and(|resolved| lang_tag_matches(&resolved, lang)),

            _ => false,
        }
    }

    fn match_pseudo_element(
        &self,
        pe: &PseudoElement,
        _context: &mut MatchingContext<Self::Impl>,
    ) -> bool {
        matches!(pe, PseudoElement::Before | PseudoElement::After)
    }

    fn apply_selector_flags(&self, flags: ElementSelectorFlags) {
        let self_flags = flags.for_self();
        if !self_flags.is_empty() {
            *self.node().selector_flags.borrow_mut() |= self_flags;
        }

        let parent_flags = flags.for_parent();
        if !parent_flags.is_empty()
            && let Some(parent) = self.parent_node()
        {
            *parent.node().selector_flags.borrow_mut() |= parent_flags;
        }
    }

    fn is_link(&self) -> bool {
        self.node().tag().map(|tag| tag == "a").unwrap_or(false)
    }

    fn is_html_slot_element(&self) -> bool {
        false
    }

    fn has_id(&self, id: &AtomIdent, case_sensitivity: selectors::attr::CaseSensitivity) -> bool {
        self.node().id_atom().is_some_and(|id_atom| {
            style::CaseSensitivityExt::eq_atom(case_sensitivity, id_atom, &id.0)
        })
    }

    fn has_class(
        &self,
        name: &AtomIdent,
        case_sensitivity: selectors::attr::CaseSensitivity,
    ) -> bool {
        let Some(class_attr) = self.node().attributes().get("class") else {
            return false;
        };

        for class in class_attr.split_ascii_whitespace() {
            let class_atom = Atom::from(class);
            if style::CaseSensitivityExt::eq_atom(case_sensitivity, &class_atom, &name.0) {
                return true;
            }
        }

        false
    }

    fn imported_part(&self, _name: &AtomIdent) -> Option<AtomIdent> {
        None
    }

    fn is_part(&self, _name: &AtomIdent) -> bool {
        false
    }

    /// `:empty` (Selectors 4 §14.2): no element children and no text of
    /// non-zero length — comments and generated `::before` / `::after` boxes
    /// do not count.
    fn is_empty(&self) -> bool {
        node_is_empty(self.tree, self.id)
    }

    fn is_root(&self) -> bool {
        // Root element is the html element (child of document)
        self.node()
            .parent
            .map(|p| matches!(self.tree.nodes[p].kind, NodeKind::Document))
            .unwrap_or(false)
    }

    fn has_custom_state(&self, _name: &AtomIdent) -> bool {
        false
    }

    /// Called for each element below one that several `:has()` are tried on,
    /// to build the filter Stylo rejects them with
    /// ([`RelativeSelectorFilterMap`]; nothing else asks).
    ///
    /// A `:has()` rejected that way is not searched for, so the elements the
    /// search would have visited get no search flags from it, and what is
    /// inserted or changed there later finds no way back to the anchor
    /// (#4002). They are the elements this is called on, so each gets the
    /// flag here; the anchor has its own from the search before the filter
    /// was built.
    ///
    /// That holds for a search below the anchor. The filter for one among its
    /// siblings is their parent's, which a search below the parent may have
    /// built already: nothing is called then, and the flags differ. So while
    /// a stylesheet has such a `:has()` there is no filter
    /// (`NodeTree::has_filter_allowed`).
    ///
    /// [`RelativeSelectorFilterMap`]: selectors::relative_selector::filter::RelativeSelectorFilterMap
    fn add_element_unique_hashes(&self, filter: &mut selectors::bloom::BloomFilter) -> bool {
        use selectors::bloom::BLOOM_HASH_MASK;
        use style::bloom::each_relevant_element_hash;
        if !self.tree.has_filter_allowed {
            return false;
        }
        self.apply_selector_flags(
            ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_ANCESTOR,
        );
        each_relevant_element_hash(*self, |hash| filter.insert_hash(hash & BLOOM_HASH_MASK));
        true
    }
}
