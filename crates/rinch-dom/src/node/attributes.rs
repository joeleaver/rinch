//! [`Attributes`], an element's attributes: interned names and (mostly
//! interned) values in one exact-sized boxed slice.
//!
//! Every element carries its attributes, so their representation is paid tens
//! of thousands of times in a long list or tree. They used to be a
//! `HashMap<String, String>`: 48 bytes inline, a table allocated for the first
//! insert with room for three entries, and two heap strings per attribute, so
//! an element with a `class` and a `style` held about 470 bytes. Most elements
//! carry one to three attributes, and most of their values repeat across
//! elements: the same `class` on every row, the same `viewBox`, `stroke-*`,
//! `xmlns` and path data on every instance of an icon.
//!
//! So an attribute here is a pair of atoms:
//!
//! * the **name** is a `web_atoms::LocalName`, the atom Stylo hands
//!   [`attr_matches`](selectors::Element::attr_matches) and
//!   [`each_attr_name`](style::dom::TElement::each_attr_name) asks for. Every
//!   HTML and SVG attribute name is a static atom there (no allocation, no
//!   lookup in the dynamic set), so a selector's attribute test compares two
//!   words, and `each_attr_name` hands out the stored atom without interning
//!   it per call.
//! * the **value** is a `style::Atom`. A value of up to seven bytes (`"16"`,
//!   `"none"`, `"round"`, a `data-rid` handler id) is stored inside the atom
//!   itself; a longer one lives once in string_cache's process-wide set,
//!   reference-counted and freed with its last user, so a thousand icons share
//!   one copy of their path data and a thousand rows one copy of their class
//!   list. A value longer than that which **changes** moves to a buffer of
//!   the attribute's own, overwritten in place by each later change, so a
//!   reactive attribute's every write does not intern a new string
//!   ([`AttrValue`], #3389).
//!
//! The pairs sit in a `Box<[_]>` sized exactly to the attributes held (16
//! bytes inline, 24 bytes a pair: the name, the value's tag and its word), in
//! insertion order. Lookups compare the
//! names in turn: with a handful of attributes that is cheaper than hashing
//! the name, and an element with many attributes (an icon's `<svg>` has ten)
//! is still a short scan. Writing an attribute that is not there yet
//! reallocates the slice by one pair; replacing a value does not.
//!
//! Writes go through [`Node::write_attribute`](super::Node::write_attribute)
//! and [`Node::erase_attribute`](super::Node::erase_attribute) only: the
//! mutators here are private to the `node` module, so the interned `id` and
//! the text-selection mark those two keep in step cannot drift.

use std::fmt;
use std::ops::Index;

use web_atoms::LocalName;

use super::attr_value::AttrValue;

/// An element's attributes (see the module docs). Iteration is in insertion
/// order; a replaced value keeps its attribute's place.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Attributes(Box<[(LocalName, AttrValue)]>);

impl Attributes {
    /// The value of attribute `name`, or `None` if the element has none.
    #[inline]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(n, _)| &**n == name).map(|(_, v)| &**v)
    }

    /// The value of attribute `name`, looked up by an interned name: what
    /// Stylo's attribute selectors ask, a word comparison a pair.
    #[inline]
    pub fn get_by_local_name(&self, name: &LocalName) -> Option<&str> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, v)| &**v)
    }

    /// Whether the element carries attribute `name`.
    #[inline]
    pub fn contains_key(&self, name: &str) -> bool {
        self.0.iter().any(|(n, _)| &**n == name)
    }

    /// How many attributes the element carries.
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the element carries no attribute.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every `(name, value)` pair, in insertion order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &str)> + '_ {
        self.0.iter().map(|(n, v)| (&**n, &**v))
    }

    /// Every attribute name, in insertion order.
    pub fn keys(&self) -> impl ExactSizeIterator<Item = &str> + '_ {
        self.0.iter().map(|(n, _)| &**n)
    }

    /// Every attribute name as its interned atom, in insertion order.
    pub fn local_names(&self) -> impl ExactSizeIterator<Item = &LocalName> + '_ {
        self.0.iter().map(|(n, _)| n)
    }

    /// Set attribute `name` to `value`: replaced in place if the element
    /// already carries it, appended otherwise.
    pub(super) fn set(&mut self, name: &str, value: &str) {
        if let Some((_, v)) = self.0.iter_mut().find(|(n, _)| &**n == name) {
            if &**v != value {
                v.replace(value);
            }
            return;
        }
        let mut pairs = std::mem::take(&mut self.0).into_vec();
        // Exactly one more: `into_boxed_slice` then keeps the allocation
        // rather than shrinking the doubled capacity `push` would leave.
        pairs.reserve_exact(1);
        pairs.push((LocalName::from(name), AttrValue::new(value)));
        self.0 = pairs.into_boxed_slice();
    }

    /// Remove attribute `name`; whether the element carried it.
    pub(super) fn remove(&mut self, name: &str) -> bool {
        let Some(at) = self.0.iter().position(|(n, _)| &**n == name) else {
            return false;
        };
        let mut pairs = std::mem::take(&mut self.0).into_vec();
        pairs.remove(at);
        self.0 = pairs.into_boxed_slice();
        true
    }
}

impl Index<&str> for Attributes {
    type Output = str;

    /// The value of attribute `name`.
    ///
    /// # Panics
    ///
    /// If the element does not carry `name`.
    fn index(&self, name: &str) -> &str {
        self.get(name)
            .unwrap_or_else(|| panic!("the element has no `{name}` attribute"))
    }
}

impl fmt::Debug for Attributes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl serde::Serialize for Attributes {
    /// A JSON object of name → value, in insertion order.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attrs(pairs: &[(&str, &str)]) -> Attributes {
        let mut a = Attributes::default();
        for (n, v) in pairs {
            a.set(n, v);
        }
        a
    }

    #[test]
    fn set_get_replace_remove() {
        let mut a = Attributes::default();
        assert!(a.is_empty());
        assert_eq!(a.get("class"), None);

        a.set("class", "row selected");
        a.set("style", "color: red");
        assert_eq!(a.len(), 2);
        assert_eq!(a.get("class"), Some("row selected"));
        assert_eq!(&a["style"], "color: red");
        assert!(a.contains_key("style"));
        assert!(!a.contains_key("Style"), "names are case-sensitive here");

        a.set("class", "row");
        assert_eq!(a.len(), 2, "a replaced value adds no pair");
        assert_eq!(a.get("class"), Some("row"));

        assert!(a.remove("class"));
        assert!(!a.remove("class"), "removing twice reports the absence");
        assert_eq!(a.get("class"), None);
        assert_eq!(a.get("style"), Some("color: red"));
        assert!(a.remove("style"));
        assert!(a.is_empty());
    }

    #[test]
    fn iteration_is_insertion_order_and_replace_keeps_place() {
        let mut a = attrs(&[("viewBox", "0 0 24 24"), ("fill", "none"), ("d", "M0 0")]);
        a.set("fill", "red");
        let pairs: Vec<_> = a.iter().collect();
        assert_eq!(
            pairs,
            [("viewBox", "0 0 24 24"), ("fill", "red"), ("d", "M0 0")]
        );
        assert_eq!(a.keys().collect::<Vec<_>>(), ["viewBox", "fill", "d"]);
        a.remove("viewBox");
        assert_eq!(a.keys().collect::<Vec<_>>(), ["fill", "d"]);
    }

    #[test]
    fn empty_value_is_present() {
        let a = attrs(&[("disabled", "")]);
        assert_eq!(a.get("disabled"), Some(""));
        assert!(a.contains_key("disabled"));
    }

    #[test]
    fn interned_name_lookup_matches_string_lookup() {
        let a = attrs(&[("data-row", "7"), ("stroke-width", "2")]);
        let name = LocalName::from("stroke-width");
        assert_eq!(a.get_by_local_name(&name), Some("2"));
        assert_eq!(a.get_by_local_name(&LocalName::from("stroke")), None);
        let names: Vec<&str> = a.local_names().map(|n| &**n).collect();
        assert_eq!(names, ["data-row", "stroke-width"]);
    }

    #[test]
    fn repeated_long_values_share_one_copy() {
        let path = "M3.5 5.5l1.5 1.5l2.5 -2.5M11 6l9 0M11 12l9 0M11 18l9 0";
        let a = attrs(&[("d", path)]);
        let b = attrs(&[("d", path)]);
        let (pa, pb) = (a.get("d").unwrap().as_ptr(), b.get("d").unwrap().as_ptr());
        assert_eq!(pa, pb, "two elements' identical path data is one string");
    }

    #[test]
    fn storage_is_exact_and_compact() {
        assert_eq!(
            std::mem::size_of::<Attributes>(),
            2 * std::mem::size_of::<usize>(),
            "a boxed slice: pointer and length"
        );
        assert_eq!(
            std::mem::size_of::<(LocalName, AttrValue)>(),
            24,
            "an attribute is a name atom and a tagged value word (#3389)"
        );
        let a = attrs(&[("a", "1"), ("b", "2"), ("c", "3")]);
        // Exactness is the type's: a boxed slice carries no spare capacity.
        assert_eq!(a.len(), 3, "one pair per attribute");
    }

    #[test]
    fn debug_and_serialize_are_maps_in_order() {
        let a = attrs(&[("id", "x"), ("class", "y")]);
        assert_eq!(format!("{a:?}"), r#"{"id": "x", "class": "y"}"#);
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            r#"{"id":"x","class":"y"}"#
        );
    }
}
