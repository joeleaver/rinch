use super::*;
use parley::fontique::CollectionOptions;
use std::cell::RefCell;

/// A device with `installed` font families, standing in for a
/// `Collection`. `populated` are the generics its platform backend already
/// filled in. Records every family name looked up, in order.
struct FakeDevice {
    installed: Vec<&'static str>,
    populated: Vec<GenericFamily>,
    asked: RefCell<Vec<String>>,
}

impl FakeDevice {
    fn new(installed: &[&'static str]) -> Self {
        Self {
            installed: installed.to_vec(),
            populated: Vec::new(),
            asked: RefCell::new(Vec::new()),
        }
    }

    fn with_populated(mut self, populated: &[GenericFamily]) -> Self {
        self.populated = populated.to_vec();
        self
    }

    fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }
}

impl FamilySource for FakeDevice {
    /// Family names, so a plan says *which* face won.
    type Family = &'static str;

    fn generic_is_empty(&mut self, generic: GenericFamily) -> bool {
        !self.populated.contains(&generic)
    }

    /// Case-insensitive, as fontique's family-name map is.
    fn family_with_faces(&mut self, name: &str) -> Option<&'static str> {
        self.asked.borrow_mut().push(name.to_string());
        self.installed
            .iter()
            .find(|f| f.eq_ignore_ascii_case(name))
            .copied()
    }
}

/// The plan the real Android table produces on this device.
fn plan(device: &mut FakeDevice) -> Vec<(GenericFamily, &'static str)> {
    plan_repairs(ANDROID_GENERIC_REPAIRS, device)
}

/// The face one generic would be repaired with, planning that row on its
/// own so `asked()` reports only the lookups that row made.
fn repaired(device: &mut FakeDevice, generic: GenericFamily) -> Option<&'static str> {
    let row = *ANDROID_GENERIC_REPAIRS
        .iter()
        .find(|(g, _)| *g == generic)
        .unwrap_or_else(|| panic!("{generic:?} is not in the repair table"));
    plan_repairs(&[row], device)
        .into_iter()
        .next()
        .map(|(_, family)| family)
}

/// The bug this module exists for: a stock device whose only monospaced
/// face is `DroidSansMono.ttf` renders `<code>` proportional.
#[test]
fn a_stock_aosp_device_resolves_every_repaired_generic() {
    let mut device = FakeDevice::new(&["Roboto", "Noto Sans", "Noto Serif", "Droid Sans Mono"]);
    assert_eq!(
        plan(&mut device),
        vec![
            (GenericFamily::Monospace, "Droid Sans Mono"),
            (GenericFamily::UiMonospace, "Droid Sans Mono"),
            (GenericFamily::UiSansSerif, "Roboto"),
            (GenericFamily::UiSerif, "Noto Serif"),
        ]
    );
}

#[test]
fn a_generic_the_platform_populated_is_left_alone() {
    let mut device =
        FakeDevice::new(&["Roboto Mono", "Noto Serif"]).with_populated(&[GenericFamily::Monospace]);
    assert_eq!(
        repaired(&mut device, GenericFamily::Monospace),
        None,
        "a populated generic must not be appended to"
    );
    assert!(
        device.asked().is_empty(),
        "a populated generic should not even be looked up"
    );
    // The rest of the table is still repaired.
    assert!(
        plan(&mut device)
            .iter()
            .any(|(g, _)| *g == GenericFamily::UiMonospace)
    );
}

#[test]
fn applying_the_plan_twice_would_change_nothing() {
    // Second pass: everything the first pass filled in now reports
    // populated, so the planner has nothing left to do.
    let mut device = FakeDevice::new(&["Roboto", "Noto Serif", "Droid Sans Mono"]);
    let first = plan(&mut device);
    assert!(!first.is_empty());
    let mut device = device.with_populated(&first.iter().map(|(g, _)| *g).collect::<Vec<_>>());
    assert_eq!(plan(&mut device), vec![]);
}

#[test]
fn the_earliest_candidate_wins_not_just_any_installed_one() {
    // Both are installed; the candidate order, not the install order,
    // decides.
    let mut device = FakeDevice::new(&["Cutive Mono", "Droid Sans Mono"]);
    assert_eq!(
        repaired(&mut device, GenericFamily::Monospace),
        Some("Droid Sans Mono")
    );
}

#[test]
fn candidates_the_device_lacks_are_skipped() {
    let mut device = FakeDevice::new(&["Noto Sans Mono"]);
    assert_eq!(
        repaired(&mut device, GenericFamily::Monospace),
        Some("Noto Sans Mono")
    );
    assert_eq!(
        device.asked(),
        vec!["Roboto Mono", "Droid Sans Mono", "Noto Sans Mono"],
        "each earlier candidate should be tried exactly once"
    );
}

#[test]
fn lookups_stop_at_the_first_hit() {
    let mut device = FakeDevice::new(&["Roboto Mono", "Droid Sans Mono"]);
    assert_eq!(
        repaired(&mut device, GenericFamily::Monospace),
        Some("Roboto Mono")
    );
    assert_eq!(
        device.asked(),
        vec!["Roboto Mono"],
        "later candidates should not be looked up once one resolves"
    );
}

#[test]
fn a_generic_with_no_candidate_installed_is_dropped_from_the_plan() {
    // A device with no monospaced face at all: nothing to append, and
    // nothing bogus appended either.
    let mut device = FakeDevice::new(&["Roboto", "Noto Serif"]);
    assert_eq!(repaired(&mut device, GenericFamily::Monospace), None);
    assert_eq!(first_available(&[], |_: &str| Some(1)), None);
}

#[test]
fn family_lookup_is_case_insensitive_like_fontique() {
    let mut device = FakeDevice::new(&["droid sans mono"]);
    assert_eq!(
        repaired(&mut device, GenericFamily::Monospace),
        Some("droid sans mono")
    );
}

#[test]
fn the_two_monospace_slots_cannot_disagree() {
    // The same list, so no device can answer `monospace` and
    // `ui-monospace` with different faces.
    let mono: Vec<_> = ANDROID_GENERIC_REPAIRS
        .iter()
        .filter(|(g, _)| matches!(g, GenericFamily::Monospace | GenericFamily::UiMonospace))
        .map(|(_, candidates)| *candidates)
        .collect();
    assert_eq!(mono.len(), 2);
    assert_eq!(mono[0], mono[1]);
}

#[test]
fn the_repair_table_is_well_formed() {
    for (generic, candidates) in ANDROID_GENERIC_REPAIRS {
        assert!(
            !candidates.is_empty(),
            "{generic:?} has no candidates, so its entry does nothing"
        );
        assert_eq!(
            ANDROID_GENERIC_REPAIRS
                .iter()
                .filter(|(g, _)| g == generic)
                .count(),
            1,
            "{generic:?} is listed twice"
        );
        for name in *candidates {
            assert!(
                GenericFamily::parse(name).is_none(),
                "{name:?} is a CSS generic name, not a family name — naming a \
                 slot label instead of a family is exactly the upstream mistake \
                 this module repairs"
            );
        }
    }
}

/// The real `Collection` adapter — not the fake — on a collection holding
/// no fonts at all: every generic reads empty, no candidate resolves, and
/// the plan is therefore empty rather than appending an id with nothing
/// behind it. (The positive path needs a device font index, so it is only
/// reachable on a real Android device.)
#[test]
fn the_collection_adapter_finds_nothing_in_an_empty_collection() {
    let mut collection = Collection::new(CollectionOptions {
        system_fonts: false,
        shared: false,
    });
    assert!(collection.generic_is_empty(GenericFamily::Monospace));
    assert_eq!(collection.family_with_faces("Droid Sans Mono"), None);
    assert!(plan_repairs(ANDROID_GENERIC_REPAIRS, &mut collection).is_empty());

    repair_generic_families(&mut collection);
    assert!(collection.generic_is_empty(GenericFamily::Monospace));
}

/// Guards the decisions documented on `ANDROID_GENERIC_REPAIRS`: these
/// slots are left empty on purpose, so filling one in should be a
/// deliberate edit here too.
#[test]
fn the_slots_without_an_honest_candidate_are_left_alone() {
    for generic in [
        GenericFamily::UiRounded,
        GenericFamily::FangSong,
        GenericFamily::Cursive,
    ] {
        assert!(
            !ANDROID_GENERIC_REPAIRS.iter().any(|(g, _)| *g == generic),
            "{generic:?} has no AOSP face worth naming — see the module docs"
        );
    }
}
/// The `claim_generic_families` tests register a real font file — family
/// ids only exist for registered fonts — under override names, so the
/// families are distinct whatever the file's own `name` table says and
/// nothing depends on the host having fonts installed.
const CLAIM_FIXTURE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

/// A no-system-fonts collection with one family per name in `names`, all
/// from [`CLAIM_FIXTURE`], plus the families' ids in the same order.
fn collection_with(names: &[&str]) -> (Collection, Vec<FamilyId>) {
    use parley::fontique::{Blob, CollectionOptions, FontInfoOverride};
    let mut collection = Collection::new(CollectionOptions {
        system_fonts: false,
        shared: false,
    });
    let ids = names
        .iter()
        .map(|name| {
            let registered = collection.register_fonts(
                Blob::new(std::sync::Arc::new(CLAIM_FIXTURE)),
                Some(FontInfoOverride {
                    family_name: Some(name),
                    ..Default::default()
                }),
            );
            assert_eq!(registered.len(), 1, "one file, one family");
            registered[0].0
        })
        .collect();
    (collection, ids)
}

/// The order `font-family: monospace` would try families in.
fn slot(collection: &mut Collection) -> Vec<FamilyId> {
    collection
        .generic_families(GenericFamily::Monospace)
        .collect()
}

/// A claim on a slot nobody filled is simply that face.
#[test]
fn a_claim_on_an_empty_generic_is_its_only_entry() {
    let (mut collection, ids) = collection_with(&["App Mono"]);
    claim_generic_families(
        &mut collection,
        GenericFamily::Monospace,
        ids.iter().copied(),
    );
    assert_eq!(slot(&mut collection), ids);
}

/// The reason this helper exists instead of `append_generic_families`:
/// the #322 repair has already **appended** a platform family into the
/// slot by the time an app font registers (it runs at context
/// construction), so an appended claim would resolve second. A claim goes
/// ahead of the incumbent — and keeps it, so a character the claimed face
/// lacks can still fall through to the platform's.
#[test]
fn a_claim_goes_ahead_of_a_repair_filled_slot_and_keeps_it() {
    let (mut collection, ids) = collection_with(&["Platform Mono", "App Mono"]);
    let (platform, app) = (ids[0], ids[1]);
    // What `repair_generic_families` does to an empty slot.
    collection.append_generic_families(GenericFamily::Monospace, core::iter::once(platform));

    claim_generic_families(
        &mut collection,
        GenericFamily::Monospace,
        core::iter::once(app),
    );
    assert_eq!(
        slot(&mut collection),
        vec![app, platform],
        "the declared face resolves first; the repaired one stays as the fallthrough"
    );
}

/// Two claims on one slot: the most recent goes first. The case is
/// degenerate — a real app declares one face per generic — but the order
/// is documented, so it is pinned.
#[test]
fn the_most_recent_claim_on_a_slot_goes_first() {
    let (mut collection, ids) = collection_with(&["First Mono", "Second Mono"]);
    let (first, second) = (ids[0], ids[1]);
    claim_generic_families(
        &mut collection,
        GenericFamily::Monospace,
        core::iter::once(first),
    );
    claim_generic_families(
        &mut collection,
        GenericFamily::Monospace,
        core::iter::once(second),
    );
    assert_eq!(slot(&mut collection), vec![second, first]);
}

/// `parley_font_family` (#1198) on a collection with no system fonts, so
/// what resolves is exactly what the test registered.
/// What font data fills (#2102, review of PR #2122): a color-emoji face
/// and a face with no basic Latin are not text faces, and on a platform
/// that maps a plain generic its `ui-*` and `system-ui` companions are
/// left alone even where the platform leaves them empty.
mod data_fill {
    use super::super::{FaceClass, classify_face, fill_empty_generics};
    use parley::fontique::{
        Blob, Collection, CollectionOptions, FamilyId, FontInfoOverride, GenericFamily,
    };

    const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
    /// Noto Color Emoji cut to U+1F600: `CBDT`/`CBLC` bitmaps,
    /// `post.isFixedPitch` 1 and PANOSE proportion 9 — it *declares*
    /// itself monospaced.
    const EMOJI: &[u8] = include_bytes!("../../../assets/fonts/NotoColorEmoji-U1F600.ttf");

    /// The offset of table `tag`'s record in the table directory.
    fn record(data: &[u8], tag: &[u8; 4]) -> usize {
        let count = u16::from_be_bytes([data[4], data[5]]) as usize;
        (0..count)
            .map(|i| 12 + 16 * i)
            .find(|r| &data[*r..*r + 4] == tag)
            .expect("table present")
    }

    fn table(data: &[u8], tag: &[u8; 4]) -> usize {
        let r = record(data, tag);
        u32::from_be_bytes(data[r + 8..r + 12].try_into().unwrap()) as usize
    }

    /// `post.isFixedPitch` set to `fixed`.
    fn fixed_pitch(mut data: Vec<u8>, fixed: bool) -> Vec<u8> {
        let post = table(&data, b"post");
        data[post + 12..post + 16].copy_from_slice(&u32::from(fixed).to_be_bytes());
        data
    }

    /// The emoji face with nothing color about it and no declared class:
    /// `CBDT` renamed `CBDA` (still sorted ahead of `CBLC`), not fixed
    /// pitch, IBM class and PANOSE zero. What is left is a face whose
    /// cmap has no Latin — an icon or symbol font's shape.
    fn symbol_face() -> Vec<u8> {
        let mut data = fixed_pitch(EMOJI.to_vec(), false);
        let r = record(&data, b"CBDT");
        data[r..r + 4].copy_from_slice(b"CBDA");
        let os2 = table(&data, b"OS/2");
        data[os2 + 30..os2 + 42].fill(0);
        data
    }

    fn bare() -> Collection {
        Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        })
    }

    /// Register `data` as family `name` and fill as `register_font_data`
    /// does; the family's id.
    fn register(collection: &mut Collection, data: Vec<u8>, name: &str) -> FamilyId {
        let families = collection.register_fonts(
            Blob::new(std::sync::Arc::new(data.clone())),
            Some(FontInfoOverride {
                family_name: Some(name),
                ..Default::default()
            }),
        );
        fill_empty_generics(collection, &data, &families);
        families[0].0
    }

    fn slot(collection: &mut Collection, generic: GenericFamily) -> Vec<FamilyId> {
        collection.generic_families(generic).collect()
    }

    #[test]
    fn a_color_emoji_face_is_not_monospace() {
        assert_eq!(classify_face(EMOJI, 0), FaceClass::Display);
    }

    /// A color table alone makes a face an emoji face, Latin or not
    /// (color emoji fonts commonly map the ASCII digits and `#`): Inter
    /// with its `GDEF` table renamed `COLR`, which keeps the directory
    /// sorted.
    #[test]
    fn a_face_with_a_color_table_is_display_even_with_latin() {
        let mut data = INTER.to_vec();
        let r = record(&data, b"GDEF");
        data[r..r + 4].copy_from_slice(b"COLR");
        assert_eq!(classify_face(&data, 0), FaceClass::Display);
        assert_eq!(classify_face(INTER, 0), FaceClass::SansSerif, "control");
    }

    #[test]
    fn a_face_with_no_basic_latin_is_not_a_text_face() {
        assert_eq!(classify_face(&symbol_face(), 0), FaceClass::Display);
        // Positive control: the same rewrite on a Latin face is sans.
        assert_eq!(
            classify_face(&fixed_pitch(INTER.to_vec(), false), 0),
            FaceClass::SansSerif
        );
    }

    /// wasm shape: an emoji face registered before a monospaced text face
    /// leaves `monospace` to the text face; an icon face registered
    /// before a sans face leaves `sans-serif` to it.
    #[test]
    fn emoji_and_symbol_faces_leave_empty_slots_to_text_faces() {
        let mut collection = bare();
        register(&mut collection, EMOJI.to_vec(), "Emoji");
        register(&mut collection, symbol_face(), "Icons");
        let mono = register(&mut collection, fixed_pitch(INTER.to_vec(), true), "Mono");
        let sans = register(&mut collection, INTER.to_vec(), "Sans");
        assert_eq!(slot(&mut collection, GenericFamily::Monospace), [mono]);
        assert_eq!(slot(&mut collection, GenericFamily::UiMonospace), [mono]);
        assert_eq!(slot(&mut collection, GenericFamily::SansSerif), [sans]);
    }

    /// Desktop shape: the platform maps `sans-serif`, `serif` and
    /// `monospace` (fontconfig does) but not their `ui-*` forms. Data
    /// fills none of them: the theme's monospace stack starts with
    /// `ui-monospace`, so filling it switched every code element's face.
    #[test]
    fn companions_stay_empty_where_the_platform_maps_the_plain_generic() {
        let mut collection = bare();
        // The platform's face: registered, not filled.
        let platform = collection.register_fonts(
            Blob::new(std::sync::Arc::new(INTER)),
            Some(FontInfoOverride {
                family_name: Some("Platform"),
                ..Default::default()
            }),
        )[0]
        .0;
        for generic in [
            GenericFamily::SansSerif,
            GenericFamily::Serif,
            GenericFamily::Monospace,
        ] {
            collection.set_generic_families(generic, core::iter::once(platform));
        }
        register(&mut collection, fixed_pitch(INTER.to_vec(), true), "Mono");
        register(&mut collection, INTER.to_vec(), "Sans");
        for generic in [
            GenericFamily::UiMonospace,
            GenericFamily::UiSansSerif,
            GenericFamily::SystemUi,
        ] {
            assert!(slot(&mut collection, generic).is_empty(), "{generic:?}");
        }
        assert_eq!(slot(&mut collection, GenericFamily::Monospace), [platform]);
    }
}
