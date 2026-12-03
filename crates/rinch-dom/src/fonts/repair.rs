use parley::fontique::{Collection, FamilyId, GenericFamily};

#[cfg(test)]
mod tests;

/// Fill in the generic families this platform's fontique backend left empty.
///
/// A no-op on every platform but Android. Idempotent, and it never overrides a
/// generic the backend did populate.
pub fn repair_generic_families(collection: &mut Collection) {
    for (generic, family) in plan_repairs(GENERIC_REPAIRS, collection) {
        collection.append_generic_families(generic, core::iter::once(family));
    }
}

/// Put families an app *declared* for a generic at the head of that slot.
///
/// The claim goes to the front, not the tail, because of who else writes the
/// slot. fontique resolves a generic from the collection's own list first and
/// the platform backend's map second, so `append_generic_families` — which
/// extends the tail of the collection's own list — is already ahead of
/// fontconfig. But [`repair_generic_families`] fills an empty slot by
/// appending into that same list, at context construction, before any app
/// font has a chance to register: an appended claim would sit *behind* the
/// repair's platform face and silently lose, on Android only. A face the app
/// explicitly declared for a slot outranks any platform fallback, so a claim
/// is a prepend.
///
/// What was in the slot stays behind the claim rather than being replaced, so
/// a character the claimed face lacks can still fall through to the platform's
/// entry. When several claims name the same slot, the most recent goes first.
pub fn claim_generic_families(
    collection: &mut Collection,
    generic: GenericFamily,
    families: impl Iterator<Item = FamilyId>,
) {
    let incumbents: Vec<FamilyId> = collection.generic_families(generic).collect();
    collection.set_generic_families(generic, families.chain(incumbents));
}

/// The CSS generic class a face declares for itself, read from its own tables
/// (#2102). What a browser's generic matching keys on, and the only basis
/// [`fill_empty_generics`] puts a face in a slot on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceClass {
    /// A sans-serif text face, or one that declares no class at all.
    SansSerif,
    /// A serif text face.
    Serif,
    /// A fixed-pitch face.
    Monospace,
    /// A face that declares itself something no text generic means: script,
    /// handwritten, decorative, ornamental or symbol.
    Display,
}

impl FaceClass {
    /// The generic slots a face of this class can fill when they are empty:
    /// the plain generic first, then its companions, which are filled only
    /// together with it (see [`fill_empty_generics`]). `Display` fills none.
    pub fn generics(self) -> &'static [GenericFamily] {
        match self {
            // `system-ui` with it: a theme's stack that names no family ends
            // in one of the two, and on wasm there is nothing else for either
            // to mean (what `register_font_data` always claimed).
            FaceClass::SansSerif => &[
                GenericFamily::SansSerif,
                GenericFamily::SystemUi,
                GenericFamily::UiSansSerif,
            ],
            FaceClass::Serif => &[GenericFamily::Serif, GenericFamily::UiSerif],
            FaceClass::Monospace => &[GenericFamily::Monospace, GenericFamily::UiMonospace],
            FaceClass::Display => &[],
        }
    }
}

/// The class face `index` of the font file `data` declares; see the match
/// below for the order. [`FaceClass::SansSerif`] when it declares none (or
/// cannot be read).
///
/// Not a text face at all, first (review of PR #2122): a face with color
/// glyph tables (`COLR`, `CBDT`, `sbix`, `SVG `) is an emoji face, which
/// Noto Color Emoji shows also *declares* itself fixed pitch (PANOSE
/// proportion 9, `isFixedPitch` 1); and a face whose cmap has neither `A`
/// nor `a` is an icon or symbol face (FontAwesome, Noto Sans Symbols), which
/// declares no class at all. Both are [`FaceClass::Display`].
///
/// Then fixed pitch, so a monospaced slab serif is `Monospace`. Then the IBM
/// class: 1–5 and 7 are serif classes, 8 sans serif, 9 ornamental, 10
/// script and 12 symbolic. Then PANOSE, whose family kind is 2 for Latin text
/// (its serif-style digit 11–15 is a sans, 2–10 a serif; its proportion 9 is
/// monospaced) and 3, 4 and 5 for handwritten, decorative and symbol faces.
/// Many text fonts leave both at 0 ("no classification"), and those are
/// treated as sans serif, the class every face registered as data had before
/// #2102.
pub fn classify_face(data: &[u8], index: u32) -> FaceClass {
    use skrifa::MetadataProvider;
    use skrifa::raw::TableProvider;
    use skrifa::raw::types::Tag;
    let Ok(face) = skrifa::FontRef::from_index(data, index) else {
        return FaceClass::SansSerif;
    };
    let color = [b"COLR", b"CBDT", b"sbix", b"SVG "]
        .into_iter()
        .any(|tag| face.table_data(Tag::new(tag)).is_some());
    let charmap = face.charmap();
    if color || (charmap.map('A').is_none() && charmap.map('a').is_none()) {
        return FaceClass::Display;
    }
    if face.post().is_ok_and(|post| post.is_fixed_pitch() != 0) {
        return FaceClass::Monospace;
    }
    let Ok(os2) = face.os2() else {
        return FaceClass::SansSerif;
    };
    match (os2.s_family_class() >> 8) & 0xff {
        1..=5 | 7 => return FaceClass::Serif,
        8 => return FaceClass::SansSerif,
        9 | 10 | 12 => return FaceClass::Display,
        _ => {}
    }
    let panose = os2.panose_10();
    match panose.first().copied() {
        Some(2) => match (panose.get(3).copied(), panose.get(1).copied()) {
            (Some(9), _) => FaceClass::Monospace,
            (_, Some(2..=10)) => FaceClass::Serif,
            _ => FaceClass::SansSerif,
        },
        Some(3..=5) => FaceClass::Display,
        _ => FaceClass::SansSerif,
    }
}

/// Put each family registered from `data` into the generic slots its class
/// can fill ([`classify_face`], [`FaceClass::generics`]), **only where the
/// slot is empty** (#2102).
///
/// For font data an app hands over without saying what it is
/// (`RinchApp::register_font_data`, the embed's fonts): on a platform with no
/// fonts of its own (wasm, an embed with none), `font-family: sans-serif` has
/// to mean something, and the first face of the right class is it. A slot
/// that is already filled — the platform's mapping on a desktop, or an
/// earlier face — is left as it is, so a later registration never changes
/// what a generic means. It used to prepend every face to `sans-serif`, so
/// the last one registered, a script face as easily as a text face, became
/// what every `sans-serif` element drew in. A face meant for a slot that is
/// already filled is claimed explicitly (`AppFont::sans_serif`,
/// [`claim_generic_families`]).
///
/// The companions of a plain generic (`system-ui` and `ui-sans-serif` for
/// `sans-serif`, `ui-serif`, `ui-monospace`) are filled only together with
/// it — when the plain slot was empty too. fontconfig maps the plain
/// generics and `system-ui` but no `ui-*` one, so filling an empty `ui-*`
/// slot on a desktop changed what the theme's monospace stack, which starts
/// with `ui-monospace`, drew in (review of PR #2122). So on a desktop data
/// fills nothing.
pub fn fill_empty_generics(
    collection: &mut Collection,
    data: &[u8],
    families: &[(FamilyId, Vec<parley::fontique::FontInfo>)],
) {
    for (family, fonts) in families {
        let index = fonts.first().map_or(0, |font| font.index());
        let generics = classify_face(data, index).generics();
        let Some(plain) = generics.first() else {
            continue;
        };
        if collection.generic_families(*plain).next().is_some() {
            continue;
        }
        for generic in generics {
            if collection.generic_families(*generic).next().is_none() {
                collection.append_generic_families(*generic, core::iter::once(*family));
            }
        }
    }
}

/// Monospace candidates, in preference order.
///
/// `Roboto Mono` first because it is the face that matches the Roboto UI font
/// on a device that has it; `Droid Sans Mono` is the canonical AOSP monospace
/// (`/system/fonts/DroidSansMono.ttf` — the file `fonts.xml`'s own `monospace`
/// family names) and is present on essentially every device; `Noto Sans Mono`
/// covers newer Noto-only images; `Cutive Mono` is the last resort — a
/// typewriter serif, but a monospaced one, and `fonts.xml` already uses it for
/// `serif-monospace`.
#[cfg(any(target_os = "android", test))]
const MONOSPACE_CANDIDATES: &[&str] = &[
    "Roboto Mono",
    "Droid Sans Mono",
    "Noto Sans Mono",
    "Cutive Mono",
];

/// Sans-serif candidates — the names fontique's own Android backend uses for
/// [`GenericFamily::SansSerif`], which do resolve.
#[cfg(any(target_os = "android", test))]
const SANS_SERIF_CANDIDATES: &[&str] = &["Roboto Flex", "Roboto", "Noto Sans"];

/// Serif candidates — as fontique's own [`GenericFamily::Serif`].
#[cfg(any(target_os = "android", test))]
const SERIF_CANDIDATES: &[&str] = &["Noto Serif"];

/// Candidate family names for each generic family fontique's Android backend
/// leaves empty, in preference order.
///
/// The `ui-*` slots mirror their non-`ui-` counterparts — `ui-monospace` shares
/// [`MONOSPACE_CANDIDATES`] with `monospace` exactly so the two can never
/// disagree, which they otherwise could inside a single font stack.
///
/// Deliberately absent:
///
/// - `ui-rounded` — AOSP ships no rounded UI face at all. Mirroring sans-serif
///   would answer with a face that is not rounded; leaving the slot empty lets
///   a stack fall through to its next entry, which is what every other platform
///   does with this generic.
/// - `fangsong` — fangsong is a specific style, between Song and Kai. Android's
///   CJK faces are `Noto Sans/Serif CJK`, neither of which is one, so there is
///   no honest candidate and the slot stays empty rather than answering with
///   the wrong style.
/// - `cursive` — fontique already names a real family (`Dancing Script`). It is
///   not on every device, but AOSP has no second cursive face to fall back to,
///   so there is nothing to add.
#[cfg(any(target_os = "android", test))]
const ANDROID_GENERIC_REPAIRS: &[(GenericFamily, &[&str])] = &[
    (GenericFamily::Monospace, MONOSPACE_CANDIDATES),
    (GenericFamily::UiMonospace, MONOSPACE_CANDIDATES),
    (GenericFamily::UiSansSerif, SANS_SERIF_CANDIDATES),
    (GenericFamily::UiSerif, SERIF_CANDIDATES),
];

/// The repairs that apply to the platform being compiled for. Empty everywhere
/// but Android, so no other platform pays for this.
#[cfg(target_os = "android")]
const GENERIC_REPAIRS: &[(GenericFamily, &[&str])] = ANDROID_GENERIC_REPAIRS;
#[cfg(not(target_os = "android"))]
const GENERIC_REPAIRS: &[(GenericFamily, &[&str])] = &[];

/// What [`plan_repairs`] needs of a font collection.
///
/// A trait rather than a pair of closures so a host test can stand a fake in
/// for a `Collection` — none of this can be tested any other way, because its
/// only live call site is `#[cfg(target_os = "android")]` and CI has no Android
/// target.
trait FamilySource {
    /// How this source names a font family.
    type Family;

    /// Whether this generic currently resolves to no family at all.
    fn generic_is_empty(&mut self, generic: GenericFamily) -> bool;

    /// The family with this name, if the source has an actual face for it.
    fn family_with_faces(&mut self, name: &str) -> Option<Self::Family>;
}

impl FamilySource for Collection {
    type Family = FamilyId;

    fn generic_is_empty(&mut self, generic: GenericFamily) -> bool {
        self.generic_families(generic).next().is_none()
    }

    /// The has-a-face check is not redundant: parsing `fonts.xml` interns
    /// family names with nothing attached (`<family name="monospace">` is the
    /// reason this module exists), so a name resolving to an id is not by
    /// itself evidence that any font is behind it — appending such an id would
    /// leave the generic just as dead as before, while shadowing a candidate
    /// that would have worked.
    fn family_with_faces(&mut self, name: &str) -> Option<FamilyId> {
        let id = self.family_id(name)?;
        let family = self.family(id)?;
        (!family.fonts().is_empty()).then_some(id)
    }
}

/// The repairs to apply to `source`: for each generic in `table` that the
/// source reports empty, the first candidate family it actually has.
///
/// Generics the platform populated are skipped, so a device fontique got right
/// — or a future upstream fix — is left alone, and applying the plan twice
/// changes nothing the second time.
fn plan_repairs<S: FamilySource>(
    table: &[(GenericFamily, &[&str])],
    source: &mut S,
) -> Vec<(GenericFamily, S::Family)> {
    let mut plan = Vec::new();
    for (generic, candidates) in table {
        if !source.generic_is_empty(*generic) {
            continue;
        }
        if let Some(family) = first_available(candidates, |name| source.family_with_faces(name)) {
            plan.push((*generic, family));
        }
    }
    plan
}

/// The first candidate name that `lookup` resolves, in order.
fn first_available<T>(candidates: &[&str], mut lookup: impl FnMut(&str) -> Option<T>) -> Option<T> {
    candidates.iter().find_map(|name| lookup(name))
}
