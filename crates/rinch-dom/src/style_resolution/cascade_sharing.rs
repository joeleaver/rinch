//! Sharing one Stylo `ComputedValues` between elements whose cascades had
//! the same inputs.
//!
//! Stylo's cascade turns an element's rule node, its parent's style and the
//! style it blockifies against into a `ComputedValues`, copying every style
//! struct a declaration writes (the font for a `font-size`, the box for a
//! `display`, …). A tree or list repeats one row's elements a thousand times
//! with the same classes, and each used to get a `ComputedValues` and copied
//! structs of its own: 5,004 elements of a 1,000-row tree held 5,004
//! `ComputedValues` and 21,044 structs (`rinch-dom/examples/style_rows_probe.rs`).
//!
//! Browsers share these with Stylo's style sharing cache, which runs inside
//! Stylo's own traversal. Rinch runs its own style walk, so that cache never
//! runs (nor does the per-traversal rule cache, which shares only the reset
//! structs). This cache does the same job one step later, after matching:
//! **an element whose cascade inputs equal an earlier element's is given that
//! element's `ComputedValues`**, and the cascade is not run. The inputs are
//! the [`CascadeKey`]:
//!
//! - **the rule node.** It is everything the element matched, in order: the
//!   selectors (so its classes, id, attributes, `:hover` / `:focus` and the
//!   other states, `:nth-child` and the other structural pseudo-classes, and
//!   isolation all reach the key through it), its presentational hints and its
//!   `style` attribute. Equal inline styles name one declaration block
//!   (`declaration_blocks`), so they make one rule node.
//! - **the parent's style and the layout parent's style, by identity.** The
//!   key holds both, so neither can be freed and its address reused while
//!   the entry lives. Children of elements that share a style then share
//!   theirs: a whole row subtree shares.
//! - **what the cascade reads from the element itself**: the cascade-input
//!   flags matching produced, its tag (Stylo's adjuster treats some elements
//!   apart, `<a>` is a link), and whether it is the root.
//!
//! A cascade that read anything else of the element or the document is never
//! stored, so it is never handed to another element ([`shareable`]): `attr()`,
//! `sibling-index()` / `sibling-count()`, viewport units, container units or
//! queries, and font metrics (`ex`, `ch`, `cap`, `ic`, which depend on what
//! fonts are loaded). A pseudo-element node (a list marker) does not take
//! part. An element with animation samples shares its rules-only style (its
//! `base_style`), never the second cascade that adds the samples
//! (`cascade_element`).
//!
//! What the cascade reads from the whole document clears the cache when it
//! changes ([`CascadeSharingCache::clear`]): the stylesheets (a flush that
//! rebuilds the cascade data: registered custom properties, layer order), the
//! root style (`rex`, `rch`, `ric` resolve against it, and no flag records
//! that), and every full restyle (a flipped media query, a new device pixel
//! ratio, a new root font size behind `rem`, a theme). A Device rebuilt for a
//! new viewport size alone keeps it: a style that read the viewport is never
//! stored.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};

use rustc_hash::FxHashMap;
use servo_arc::Arc as ServoArc;
use style::LocalName;
use style::computed_value_flags::ComputedValueFlags;
use style::properties::ComputedValues;
use style::rule_tree::StrongRuleNode;

/// The map is pruned of styles no element holds any more once it is this
/// large, and after each prune once it has doubled (amortized O(1) per
/// insertion), and when the document has freed half its nodes.
const PRUNE_FLOOR: usize = 256;

/// The inputs of one element's cascade. See the [module documentation](self).
pub(crate) struct CascadeKey {
    pub(crate) rules: StrongRuleNode,
    pub(crate) parent: Option<ServoArc<ComputedValues>>,
    pub(crate) layout_parent: Option<ServoArc<ComputedValues>>,
    pub(crate) flags: ComputedValueFlags,
    pub(crate) tag: LocalName,
    pub(crate) is_root: bool,
}

fn addr(style: &Option<ServoArc<ComputedValues>>) -> usize {
    style
        .as_ref()
        .map_or(0, |s| &**s as *const ComputedValues as usize)
}

impl PartialEq for CascadeKey {
    fn eq(&self, other: &Self) -> bool {
        self.rules == other.rules
            && addr(&self.parent) == addr(&other.parent)
            && addr(&self.layout_parent) == addr(&other.layout_parent)
            && self.flags == other.flags
            && self.tag == other.tag
            && self.is_root == other.is_root
    }
}

impl Eq for CascadeKey {}

impl Hash for CascadeKey {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.rules.hash(h);
        addr(&self.parent).hash(h);
        addr(&self.layout_parent).hash(h);
        self.flags.bits().hash(h);
        self.tag.hash(h);
        self.is_root.hash(h);
    }
}

/// Whether a cascade's result may be given to another element with the same
/// [`CascadeKey`]: it read nothing of its element, or of the document, that
/// the key and [`CascadeSharingCache::clear`] do not cover. `read_attrs` is
/// whether it read an attribute (`TElement::get_attr`).
pub(crate) fn shareable(style: &ComputedValues, read_attrs: bool) -> bool {
    const ELEMENT_OR_FONT_DEPENDENT: ComputedValueFlags =
        ComputedValueFlags::DEPENDS_ON_SELF_FONT_METRICS
            .union(ComputedValueFlags::DEPENDS_ON_INHERITED_FONT_METRICS)
            .union(ComputedValueFlags::USES_VIEWPORT_UNITS)
            .union(ComputedValueFlags::USES_VIEWPORT_UNITS_ON_CONTAINER_QUERIES)
            .union(ComputedValueFlags::USES_CONTAINER_UNITS)
            .union(ComputedValueFlags::DEPENDS_ON_CONTAINER_STYLE_QUERY)
            .union(ComputedValueFlags::USES_FONT_OR_WM_RELATIVE_UNITS_ON_CONTAINER_QUERIES)
            .union(ComputedValueFlags::USES_SIBLING_COUNT)
            .union(ComputedValueFlags::USES_SIBLING_INDEX)
            .union(ComputedValueFlags::IS_RELEVANT_LINK_VISITED);
    !read_attrs
        && !style.flags.intersects(ELEMENT_OR_FONT_DEPENDENT)
        && style
            .attribute_references
            .as_ref()
            .is_none_or(|refs| refs.is_empty())
        && style.rules.is_some()
}

/// The `ComputedValues` the cascade made, by [`CascadeKey`]. See the
/// [module documentation](self). In a `RefCell`: the cascade looks it up
/// while a `RinchNode` borrows the tree.
#[derive(Default)]
pub(crate) struct CascadeSharingCache(RefCell<Inner>);

#[derive(Default)]
struct Inner {
    map: FxHashMap<CascadeKey, ServoArc<ComputedValues>>,
    /// Prune when the map grows past this (at least [`PRUNE_FLOOR`]).
    prune_above: usize,
    /// The most nodes the document has held since the last prune.
    peak_nodes: usize,
}

impl CascadeSharingCache {
    /// The style an earlier cascade with these inputs made, if one is kept.
    pub(crate) fn get(&self, key: &CascadeKey) -> Option<ServoArc<ComputedValues>> {
        self.0.borrow().map.get(key).cloned()
    }

    /// Keep `style` as what a cascade with `key`'s inputs makes. The caller
    /// checked [`shareable`]. `live_nodes` is how many nodes the document
    /// holds now.
    pub(crate) fn insert(
        &self,
        key: CascadeKey,
        style: ServoArc<ComputedValues>,
        live_nodes: usize,
    ) {
        let mut inner = self.0.borrow_mut();
        inner.peak_nodes = inner.peak_nodes.max(live_nodes);
        inner.map.insert(key, style);
        if inner.map.len() > inner.prune_above.max(PRUNE_FLOOR) {
            inner.prune();
        }
    }

    /// The document freed nodes and holds `live` now. Once that is half the
    /// peak since the last prune, drop what only this map still holds, as
    /// `StyleSharingCache::note_nodes_freed` does.
    pub(crate) fn note_nodes_freed(&self, live: usize) {
        let mut inner = self.0.borrow_mut();
        if live * 2 <= inner.peak_nodes && !inner.map.is_empty() {
            inner.prune();
            inner.peak_nodes = live;
        }
    }

    /// Drop what only this map still holds, now
    /// (`RinchDocument::release_unused_styles`).
    pub(crate) fn prune(&self) {
        self.0.borrow_mut().prune();
    }

    /// Forget every style: something every cascade reads changed (the
    /// Device, the stylesheets, the root style).
    pub(crate) fn clear(&self) {
        let mut inner = self.0.borrow_mut();
        inner.map = FxHashMap::default();
        inner.prune_above = 0;
    }

    /// How many styles the map holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.borrow().map.len()
    }
}

impl Inner {
    /// Drop the entries whose style no element holds. An entry's key holds
    /// its parent's style, which may be what keeps another entry's style
    /// alive, so this repeats until nothing more goes.
    fn prune(&mut self) {
        loop {
            let before = self.map.len();
            self.map.retain(|_, style| !style.is_unique());
            if self.map.len() == before {
                break;
            }
        }
        self.prune_above = self.map.len() * 2;
    }
}

#[cfg(test)]
#[path = "cascade_sharing_tests.rs"]
mod tests;
