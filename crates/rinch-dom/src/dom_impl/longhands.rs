//! The longhands a declaration sets, and whether a later declaration covers
//! an earlier one: what the inline-style merge asks of Stylo's property
//! tables.

use style::properties::{LonghandId, PropertyDeclarationId, PropertyId, ShorthandId};

/// The longhands a declaration of `name` sets: itself for a longhand, its
/// sub-properties for a shorthand, none for a custom or unknown property (a
/// custom property is one name, and two declarations of it never coexist in a
/// split attribute).
pub(super) fn declared_longhands(name: &str) -> Vec<LonghandId> {
    Longhands::of(name).iter().collect()
}

/// [`declared_longhands`] as a value that can be walked without collecting
/// it: what the overlap test reads for every declaration after a written
/// one, on every `set_style` (#3389).
#[derive(Clone, Copy)]
pub(super) enum Longhands {
    /// A custom or unknown property.
    None,
    /// A longhand: itself.
    One(LonghandId),
    /// A shorthand: its sub-properties.
    Shorthand(ShorthandId),
}

impl Longhands {
    pub(super) fn of(name: &str) -> Self {
        // A custom property sets no longhand; asking Stylo would intern its
        // name as an atom.
        if name.starts_with("--") {
            return Longhands::None;
        }
        match PropertyId::parse_enabled_for_all_content(name) {
            Ok(id) => match id.as_shorthand() {
                Ok(shorthand) => Longhands::Shorthand(shorthand),
                Err(PropertyDeclarationId::Longhand(longhand)) => Longhands::One(longhand),
                Err(PropertyDeclarationId::Custom(_)) => Longhands::None,
            },
            Err(()) => Longhands::None,
        }
    }

    pub(super) fn iter(self) -> impl Iterator<Item = LonghandId> {
        let (shorthand, longhand) = match self {
            Longhands::None => (None, None),
            Longhands::One(longhand) => (None, Some(longhand)),
            Longhands::Shorthand(shorthand) => (Some(shorthand), None),
        };
        shorthand
            .into_iter()
            .flat_map(ShorthandId::longhands)
            .chain(longhand)
    }
}

/// Whether a declaration setting `later` decides any longhand of one setting
/// `earlier` when it comes after it (#470): they share a longhand, or — CSSOM's
/// logical-property-group step, which Stylo's `prepare_for_update` implements —
/// one is the logical twin of the other (`left` and `inset-inline-start`), a
/// different longhand that maps onto the same physical side.
pub(super) fn declarations_overlap(earlier: Longhands, later: Longhands) -> bool {
    earlier.iter().any(|a| {
        later.iter().any(|b| {
            a == b
                || (a.is_logical() != b.is_logical()
                    && a.logical_group().is_some()
                    && a.logical_group() == b.logical_group())
        })
    })
}
