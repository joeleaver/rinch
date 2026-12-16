//! The OpenType features and variation axes a text is shaped with (#3305).
//!
//! [`FontSettings`] is the computed `font-feature-settings`, the
//! `font-variant-*` longhands and `font-kerning` folded into one list of
//! OpenType features, plus the computed `font-variation-settings` and
//! `font-optical-sizing` (#3380), the computed `font-width` (`font-stretch`,
//! #3687), which picks the face, and the computed `font-size-adjust` (#3700),
//! which sets the size each font is shaped at, in the form parley takes them. `ComputedStyle::from_stylo` builds it
//! (`from_stylo/font_features.rs`); every Parley builder that shapes an
//! element's text pushes it ([`FontSettings::push_to`], or the span and
//! root-style forms), and the text caches compare it like any other shaping
//! input (`ComputedStyle::same_text_layout_inputs`).

use std::rc::Rc;

use parley::setting::{FontFeature, FontVariation, Tag};
use parley::style::{FontOpticalSizing, FontSizeAdjust, FontWidth};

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
/// `font-optical-sizing` rides along: `auto`, its initial value, is part of
/// `normal`, and parley applies it itself (the face's `opsz` axis set to the
/// font size, where the face has one); `none` is the rare value that needs
/// the allocation. So does `font-width` (#3687): `100%`, its initial value, is
/// part of `normal`; another width chooses among a family's faces (a
/// condensed face for `75%`) and sets a variable face's `wdth` axis, as
/// fontique's matching and synthesis do for a weight. And `font-size-adjust`
/// (#3700): `none`, its initial value, is part of `normal`; a factor makes
/// parley shape each font, fallback fonts included, at the size that holds
/// its own metric at that fraction of the font size
/// (`parley::FontSizeAdjust::used_size`).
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

/// What a [`FontSettings`] that is not `normal` holds: a list is non-empty,
/// the optical sizing is `none`, the width is not `100%` or there is a
/// `font-size-adjust`.
#[derive(Debug, PartialEq)]
struct Lists {
    features: Box<[FontFeature]>,
    variations: Box<[FontVariation]>,
    optical_sizing: FontOpticalSizing,
    width: FontWidth,
    size_adjust: Option<FontSizeAdjust>,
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
    /// The initial value of every property: no feature, no variation,
    /// `font-optical-sizing: auto`.
    pub const NORMAL: FontSettings = FontSettings(None);

    /// The settings for these features and variations, each list in the
    /// order parley applies it (a later tag wins), at `font-optical-sizing:
    /// auto`.
    pub fn new(features: Vec<FontFeature>, variations: Vec<FontVariation>) -> Self {
        Self::with_optical_sizing(features, variations, FontOpticalSizing::Auto)
    }

    /// [`Self::new`] with a `font-optical-sizing` (#3380).
    pub fn with_optical_sizing(
        features: Vec<FontFeature>,
        variations: Vec<FontVariation>,
        optical_sizing: FontOpticalSizing,
    ) -> Self {
        Self::with_width(features, variations, optical_sizing, FontWidth::NORMAL)
    }

    /// [`Self::with_optical_sizing`] with a `font-width` (#3687).
    pub fn with_width(
        features: Vec<FontFeature>,
        variations: Vec<FontVariation>,
        optical_sizing: FontOpticalSizing,
        width: FontWidth,
    ) -> Self {
        Self::with_size_adjust(features, variations, optical_sizing, width, None)
    }

    /// [`Self::with_width`] with a `font-size-adjust` (#3700), `None` for
    /// `none`.
    pub fn with_size_adjust(
        features: Vec<FontFeature>,
        variations: Vec<FontVariation>,
        optical_sizing: FontOpticalSizing,
        width: FontWidth,
        size_adjust: Option<FontSizeAdjust>,
    ) -> Self {
        if features.is_empty()
            && variations.is_empty()
            && optical_sizing == FontOpticalSizing::Auto
            && width == FontWidth::NORMAL
            && size_adjust.is_none()
        {
            return Self::NORMAL;
        }
        Self(Some(Rc::new(Lists {
            features: features.into(),
            variations: variations.into(),
            optical_sizing,
            width,
            size_adjust,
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

    /// The computed `font-optical-sizing` (#3380).
    pub fn optical_sizing(&self) -> FontOpticalSizing {
        self.0
            .as_deref()
            .map_or(FontOpticalSizing::Auto, |l| l.optical_sizing)
    }

    /// The computed `font-width` (#3687).
    pub fn width(&self) -> FontWidth {
        self.0.as_deref().map_or(FontWidth::NORMAL, |l| l.width)
    }

    /// The computed `font-size-adjust` (#3700), `None` for `none`.
    pub fn size_adjust(&self) -> Option<FontSizeAdjust> {
        self.0.as_deref().and_then(|l| l.size_adjust)
    }

    /// Whether every property is at its initial value.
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

    /// Push both lists, the optical sizing, the width and the size
    /// adjustment onto a ranged builder, as its defaults.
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
        builder.push_default(parley::style::StyleProperty::FontOpticalSizing(
            self.optical_sizing(),
        ));
        builder.push_default(parley::style::StyleProperty::FontWidth(self.width()));
        builder.push_default(parley::style::StyleProperty::FontSizeAdjust(
            self.size_adjust(),
        ));
    }

    /// Both lists, the optical sizing, the width and the size adjustment as
    /// the properties of an inline style span, borrowing
    /// this list (#3382): the span lives in an `IfcText` no longer than the
    /// node slab the computed style is in, so no span copies the list.
    ///
    /// Pushed by every span, `normal` included: the properties inherit, so a
    /// span inside one that turned a feature on carries the same list and
    /// pushing it changes nothing, while a span that declares
    /// `font-feature-settings: normal` there carries an empty one and must
    /// push it to turn the feature back off.
    pub fn span_props<B: parley::style::Brush>(&self) -> [parley::style::StyleProperty<'_, B>; 5] {
        [
            parley::style::StyleProperty::FontFeatures(self.parley_features()),
            parley::style::StyleProperty::FontVariations(self.parley_variations()),
            parley::style::StyleProperty::FontOpticalSizing(self.optical_sizing()),
            parley::style::StyleProperty::FontWidth(self.width()),
            parley::style::StyleProperty::FontSizeAdjust(self.size_adjust()),
        ]
    }

    /// Hash both lists, the optical sizing, the width and the size
    /// adjustment, for a cache keyed on what shaped a layout.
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
        matches!(self.optical_sizing(), FontOpticalSizing::None).hash(h);
        self.width().ratio().to_bits().hash(h);
        hash_size_adjust(self.size_adjust(), h);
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

/// Hash a `font-size-adjust` (#3700): its basis and factor.
fn hash_size_adjust<H: std::hash::Hasher>(adjust: Option<FontSizeAdjust>, h: &mut H) {
    use std::hash::Hash;
    let (basis, factor) = match adjust {
        None => (0u8, 0.0),
        Some(FontSizeAdjust::ExHeight(f)) => (1, f),
        Some(FontSizeAdjust::CapHeight(f)) => (2, f),
        Some(FontSizeAdjust::ChWidth(f)) => (3, f),
        Some(FontSizeAdjust::IcWidth(f)) => (4, f),
        Some(FontSizeAdjust::IcHeight(f)) => (5, f),
    };
    (basis, f32::to_bits(factor)).hash(h);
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
