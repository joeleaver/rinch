//! The OpenType features and variation axes a text is shaped with (#3305).
//!
//! [`FontSettings`] is the computed `font-feature-settings`, the
//! `font-variant-*` longhands and `font-kerning` folded into one list of
//! OpenType features, plus the computed `font-variation-settings`, in the
//! form parley's shaper takes them. `ComputedStyle::from_stylo` builds it
//! (`from_stylo/font_features.rs`); every Parley builder that shapes an
//! element's text pushes it ([`FontSettings::push_to`], or the span and
//! root-style forms), and the text caches compare it like any other shaping
//! input (`ComputedStyle::same_text_layout_inputs`).

use std::rc::Rc;

use parley::setting::{FontFeature, FontVariation, Tag};

/// The OpenType features and variation-axis values an element's text is
/// shaped with. Inherited, as the properties it is computed from are.
///
/// Both lists are in the order parley applies them, a later setting of a tag
/// overriding an earlier one: the features from the `font-variant-*`
/// longhands and `font-kerning` first, then `font-feature-settings`, which
/// CSS Fonts 4 §7.2 ("Feature precedence") puts last. `None` is `normal`, so
/// the common style holds no allocation and pushes parley's own empty
/// default.
///
/// One thin pointer, `None` for `normal`: a `ComputedStyle` is cloned and
/// compared whole on every restyle (`StyleSharingCache::share`), so the
/// common case costs one word to copy and one null test to compare, and two
/// styles that inherited the same lists compare by pointer.
///
/// An `Rc` and not an `Arc`: a `ComputedStyle` is neither `Send` nor `Sync`
/// (see `SharedComputedStyle`), and a clone of the style shares the lists.
#[derive(Debug, Clone, Default)]
pub struct FontSettings(Option<Rc<Lists>>);

/// The two lists of a [`FontSettings`] that is not `normal`; at least one is
/// non-empty.
#[derive(Debug, PartialEq)]
struct Lists {
    features: Box<[FontFeature]>,
    variations: Box<[FontVariation]>,
}

impl PartialEq for FontSettings {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b) || a == b,
            _ => false,
        }
    }
}

impl FontSettings {
    /// `normal` for every property: no feature, no variation.
    pub const NORMAL: FontSettings = FontSettings(None);

    /// The settings for these features and variations, each list in the
    /// order parley applies it (a later tag wins).
    pub fn new(features: Vec<FontFeature>, variations: Vec<FontVariation>) -> Self {
        if features.is_empty() && variations.is_empty() {
            return Self::NORMAL;
        }
        Self(Some(Rc::new(Lists {
            features: features.into(),
            variations: variations.into(),
        })))
    }

    /// The OpenType features, in the order they are applied.
    pub fn features(&self) -> &[FontFeature] {
        self.0.as_deref().map_or(&[], |l| &l.features)
    }

    /// The variation-axis values, in the order they are applied.
    pub fn variations(&self) -> &[FontVariation] {
        self.0.as_deref().map_or(&[], |l| &l.variations)
    }

    /// Whether every property is `normal`.
    pub fn is_normal(&self) -> bool {
        self.0.is_none()
    }

    /// The features as parley's style value, borrowing this list.
    pub fn parley_features(&self) -> parley::style::FontFeatures<'_> {
        parley::style::FontFeatures::List(std::borrow::Cow::Borrowed(self.features()))
    }

    /// The variations as parley's style value, borrowing this list.
    pub fn parley_variations(&self) -> parley::style::FontVariations<'_> {
        parley::style::FontVariations::List(std::borrow::Cow::Borrowed(self.variations()))
    }

    /// Push both lists onto a ranged builder, as its defaults.
    ///
    /// Unconditional: the empty lists are parley's own defaults, borrowed
    /// from a static, so pushing `normal` costs nothing and there is no guard
    /// to forget.
    pub fn push_to<B: parley::style::Brush>(&self, builder: &mut parley::RangedBuilder<'_, B>) {
        builder.push_default(parley::style::StyleProperty::FontFeatures(
            self.parley_features(),
        ));
        builder.push_default(parley::style::StyleProperty::FontVariations(
            self.parley_variations(),
        ));
    }

    /// Both lists as the properties of an inline style span, which outlive
    /// the style they came from (`IfcText` records them).
    ///
    /// Pushed by every span, `normal` included: the properties inherit, so a
    /// span inside one that turned a feature on carries the same list and
    /// pushing it changes nothing, while a span that declares
    /// `font-feature-settings: normal` there carries an empty one and must
    /// push it to turn the feature back off. An empty list allocates nothing.
    pub fn span_props<B: parley::style::Brush>(
        &self,
    ) -> [parley::style::StyleProperty<'static, B>; 2] {
        use std::borrow::Cow;
        let features = match self.features() {
            [] => parley::style::FontFeatures::empty(),
            list => parley::style::FontFeatures::List(Cow::Owned(list.to_vec())),
        };
        let variations = match self.variations() {
            [] => parley::style::FontVariations::empty(),
            list => parley::style::FontVariations::List(Cow::Owned(list.to_vec())),
        };
        [
            parley::style::StyleProperty::FontFeatures(features),
            parley::style::StyleProperty::FontVariations(variations),
        ]
    }

    /// Hash both lists, for a cache keyed on what shaped a layout.
    pub fn hash_into<H: std::hash::Hasher>(&self, h: &mut H) {
        use std::hash::Hash;
        self.features().len().hash(h);
        for f in self.features() {
            (f.tag.to_bytes(), f.value).hash(h);
        }
        self.variations().len().hash(h);
        for v in self.variations() {
            (v.tag.to_bytes(), v.value.to_bits()).hash(h);
        }
    }

    /// The features as a `font-feature-settings` value (`"tnum" 1, "zero"
    /// 1`), `normal` when there are none.
    pub fn features_css(&self) -> String {
        if self.features().is_empty() {
            return "normal".into();
        }
        let items: Vec<String> = self
            .features()
            .iter()
            .map(|f| format!("\"{}\" {}", tag_str(f.tag), f.value))
            .collect();
        items.join(", ")
    }

    /// The variations as a `font-variation-settings` value (`"wght" 650`),
    /// `normal` when there are none.
    pub fn variations_css(&self) -> String {
        if self.variations().is_empty() {
            return "normal".into();
        }
        let items: Vec<String> = self
            .variations()
            .iter()
            .map(|v| format!("\"{}\" {}", tag_str(v.tag), v.value))
            .collect();
        items.join(", ")
    }
}

/// A tag's four bytes as text; a byte that is not ASCII prints as `?`.
fn tag_str(tag: Tag) -> String {
    tag.to_bytes()
        .iter()
        .map(|&b| if b.is_ascii() { b as char } else { '?' })
        .collect()
}

impl serde::Serialize for FontSettings {
    /// As the two CSS values (`features`, `variations`), which is how the
    /// debug tools show a computed style.
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("FontSettings", 2)?;
        st.serialize_field("features", &self.features_css())?;
        st.serialize_field("variations", &self.variations_css())?;
        st.end()
    }
}
