mod finish_stack {
    use super::super::parley_font_family;
    use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, GenericFamily};
    use parley::style::FontFamily;

    const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

    fn context() -> parley::FontContext {
        parley::FontContext {
            collection: Collection::new(CollectionOptions {
                shared: false,
                system_fonts: false,
            }),
            ..Default::default()
        }
    }

    fn register(font_cx: &mut parley::FontContext, name: &str) -> parley::fontique::FamilyId {
        font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(FACE)),
            Some(FontInfoOverride {
                family_name: Some(name),
                ..Default::default()
            }),
        )[0]
        .0
    }

    fn source(family: FontFamily<'_>) -> String {
        match family {
            FontFamily::Source(s) => s.into_owned(),
            other => panic!("not a source list: {other:?}"),
        }
    }

    #[test]
    fn with_no_sans_serif_face_nothing_is_appended() {
        // wasm / embed before any font is registered: nothing to append,
        // and no panic.
        let mut cx = context();
        assert_eq!(
            source(parley_font_family(&mut cx, "Helvetica")),
            "Helvetica"
        );
        assert_eq!(source(parley_font_family(&mut cx, "")), "sans-serif");
    }

    #[test]
    fn a_stack_that_resolves_to_nothing_gets_the_primary_face_quoted() {
        let mut cx = context();
        let id = register(&mut cx, "Primary, Face \"1198\"");
        cx.collection
            .set_generic_families(GenericFamily::SansSerif, core::iter::once(id));
        let finished = source(parley_font_family(&mut cx, "NoSuchFamily1198"));
        assert_eq!(finished, r#"NoSuchFamily1198, 'Primary, Face "1198"'"#);
        // parley parses the quoted name back to the registered family.
        let names: Vec<_> = parley::style::FontFamilyName::parse_css_list(&finished)
            .map_while(Result::ok)
            .collect();
        assert_eq!(names.len(), 2);
        assert!(matches!(&names[1],
            parley::style::FontFamilyName::Named(n) if n == "Primary, Face \"1198\""));
        // A generic this collection left empty resolves to nothing too.
        assert_eq!(
            source(parley_font_family(&mut cx, "monospace")),
            r#"monospace, 'Primary, Face "1198"'"#
        );
    }

    #[test]
    fn a_stack_that_resolves_is_left_alone() {
        let mut cx = context();
        let id = register(&mut cx, "Primary1198");
        register(&mut cx, "Other1198");
        cx.collection
            .set_generic_families(GenericFamily::SansSerif, core::iter::once(id));
        for stack in [
            "Other1198",
            "NoSuchFamily1198, Other1198",
            "sans-serif",
            "x, sans-serif",
        ] {
            assert_eq!(source(parley_font_family(&mut cx, stack)), stack);
        }
    }

    #[test]
    fn a_claim_on_the_slot_changes_the_appended_face() {
        // The cache is keyed by the primary face, so a later claim is seen.
        let mut cx = context();
        let a = register(&mut cx, "FirstPrimary1198");
        cx.collection
            .set_generic_families(GenericFamily::SansSerif, core::iter::once(a));
        assert_eq!(
            source(parley_font_family(&mut cx, "Gone1198")),
            r#"Gone1198, "FirstPrimary1198""#
        );
        let b = register(&mut cx, "SecondPrimary1198");
        crate::fonts::claim_generic_families(
            &mut cx.collection,
            GenericFamily::SansSerif,
            core::iter::once(b),
        );
        assert_eq!(
            source(parley_font_family(&mut cx, "Gone1198")),
            r#"Gone1198, "SecondPrimary1198""#
        );
    }

    /// A context whose `sans-serif` is `Sans2255` and `serif` is
    /// `Serif2255`, so the default font is visible against both.
    fn context_with_generics() -> parley::FontContext {
        let mut cx = context();
        let sans = register(&mut cx, "Sans2255");
        let serif = register(&mut cx, "Serif2255");
        cx.collection
            .set_generic_families(GenericFamily::SansSerif, core::iter::once(sans));
        cx.collection
            .set_generic_families(GenericFamily::Serif, core::iter::once(serif));
        cx
    }

    #[test]
    fn an_exhausted_stack_ends_in_times_new_roman_as_in_chrome() {
        // #2255: Chrome draws `font-family: Oswald` (not installed) in its
        // standard font, Times New Roman; rinch drew the sans face.
        let mut cx = context_with_generics();
        register(&mut cx, "Times New Roman");
        assert_eq!(
            source(parley_font_family(&mut cx, "Oswald")),
            r#"Oswald, "Times New Roman""#
        );
    }

    #[test]
    fn without_times_an_exhausted_stack_ends_in_the_sans_serif_face() {
        // Not the serif face: on a host with no Times New Roman, Chrome
        // draws such a stack in fontconfig's "Sans" (DejaVu Sans,
        // 609.94px), never in its serif setting (review of PR #2337).
        let mut cx = context_with_generics();
        assert_eq!(
            source(parley_font_family(&mut cx, "Oswald, NoSuchFamilyX")),
            r#"Oswald, NoSuchFamilyX, "Sans2255""#
        );
        // The standard font's alternate counts: Times stands for Times
        // New Roman.
        let mut cx = context_with_generics();
        register(&mut cx, "Times");
        assert_eq!(
            source(parley_font_family(&mut cx, "Oswald")),
            r#"Oswald, "Times""#
        );
    }

    #[test]
    fn the_standard_font_is_the_apps_to_set() {
        let mut cx = context_with_generics();
        register(&mut cx, "Times New Roman");
        register(&mut cx, "AppFace2255");
        crate::fonts::set_font_defaults(
            crate::fonts::FontDefaults::default().with_standard("NotHere2255, AppFace2255, serif"),
        );
        assert_eq!(
            source(parley_font_family(&mut cx, "Oswald")),
            r#"Oswald, "AppFace2255""#
        );
        // A generic in it means that slot's first face.
        crate::fonts::set_font_defaults(
            crate::fonts::FontDefaults::default().with_standard("sans-serif"),
        );
        assert_eq!(
            source(parley_font_family(&mut cx, "Oswald")),
            r#"Oswald, "Sans2255""#
        );
        // One that resolves to nothing falls to the `sans-serif` face.
        crate::fonts::set_font_defaults(
            crate::fonts::FontDefaults::default().with_standard("NotHere2255"),
        );
        assert_eq!(
            source(parley_font_family(&mut cx, "Oswald")),
            r#"Oswald, "Sans2255""#
        );
        crate::fonts::set_font_defaults(Default::default());
    }

    #[test]
    fn a_missing_family_is_replaced_by_its_alternate_in_place() {
        // #2250: Chrome draws a missing Helvetica in Arial, ahead of the
        // next family in the list.
        let mut cx = context_with_generics();
        register(&mut cx, "Arial");
        register(&mut cx, "Tahoma2250");
        assert_eq!(
            source(parley_font_family(
                &mut cx,
                "Helvetica Neue, Helvetica, Tahoma2250, sans-serif"
            )),
            r#""Helvetica Neue", "Arial", "Tahoma2250", sans-serif"#
        );
        // ASCII case-insensitive, as Blink's table is.
        assert_eq!(
            source(parley_font_family(&mut cx, "helvetica")),
            r#""Arial""#
        );
    }

    #[test]
    fn each_alternate_pair_goes_both_ways() {
        for (asked, installed) in [
            ("Helvetica", "Arial"),
            ("Arial", "Helvetica"),
            ("Times", "Times New Roman"),
            ("Times New Roman", "Times"),
            ("Courier", "Courier New"),
            #[cfg(not(target_os = "windows"))]
            ("Courier New", "Courier"),
        ] {
            let mut cx = context_with_generics();
            register(&mut cx, installed);
            assert_eq!(
                source(parley_font_family(&mut cx, &format!("'{asked}', Gone2250"))),
                format!("\"{installed}\", \"Gone2250\""),
                "{asked}"
            );
        }
    }

    #[test]
    fn an_installed_family_or_a_missing_alternate_is_left_alone() {
        let mut cx = context_with_generics();
        register(&mut cx, "Helvetica");
        register(&mut cx, "Arial");
        // Both installed: Helvetica is drawn as Helvetica.
        assert_eq!(
            source(parley_font_family(&mut cx, "Helvetica, x")),
            "Helvetica, x"
        );
        // A missing family whose alternate is missing too is written
        // as it was, ahead of the default font.
        let mut cx = context_with_generics();
        assert_eq!(
            source(parley_font_family(&mut cx, "Courier, sans-serif")),
            "Courier, sans-serif"
        );
        // An alternate after the first family that resolves is still
        // substituted: it is what a character the first lacks reaches.
        let mut cx = context_with_generics();
        register(&mut cx, "Arial");
        assert_eq!(
            source(parley_font_family(&mut cx, "Sans2255, Helvetica")),
            r#""Sans2255", "Arial""#
        );
    }

    #[test]
    fn the_generic_defaults_head_their_slots_where_installed() {
        use crate::fonts::{FontDefaults, apply_generic_defaults};
        let mut cx = context_with_generics();
        let sans = cx
            .collection
            .generic_families(GenericFamily::SansSerif)
            .next();
        let serif = cx.collection.generic_families(GenericFamily::Serif).next();
        let tnr = register(&mut cx, "Times New Roman");
        apply_generic_defaults(&mut cx.collection, &FontDefaults::default());
        let slot = |cx: &mut parley::FontContext, g| -> Vec<_> {
            cx.collection.generic_families(g).collect()
        };
        // Chrome's `serif` is Times New Roman, ahead of the platform's;
        // no Arial here, so `sans-serif` keeps the platform's.
        assert_eq!(
            slot(&mut cx, GenericFamily::Serif),
            vec![tnr, serif.unwrap()]
        );
        assert_eq!(slot(&mut cx, GenericFamily::SansSerif), vec![sans.unwrap()]);
        // Idempotent: the head is not added twice.
        apply_generic_defaults(&mut cx.collection, &FontDefaults::default());
        assert_eq!(
            slot(&mut cx, GenericFamily::Serif),
            vec![tnr, serif.unwrap()]
        );
        // The alternate counts, and `None` leaves a slot alone.
        let mut cx = context_with_generics();
        let sans = cx
            .collection
            .generic_families(GenericFamily::SansSerif)
            .next();
        let helvetica = register(&mut cx, "Helvetica");
        register(&mut cx, "Times New Roman");
        let serif = cx.collection.generic_families(GenericFamily::Serif).next();
        apply_generic_defaults(
            &mut cx.collection,
            &FontDefaults::default().with_serif(None),
        );
        assert_eq!(
            slot(&mut cx, GenericFamily::SansSerif),
            vec![helvetica, sans.unwrap()]
        );
        assert_eq!(slot(&mut cx, GenericFamily::Serif), vec![serif.unwrap()]);
    }
}

/// Which clusters count as emoji presentation (#1204).
mod emoji_presentation {
    use super::super::emoji_presentation_ranges as ranges;

    #[test]
    fn text_with_no_emoji_presentation_has_no_ranges() {
        for text in [
            "",
            "abc 123 #*",
            "\u{a9}\u{ae}\u{2122}\u{2194}",
            // U+2764 is `Emoji` but text-default; U+2026 is neither.
            "\u{2764}\u{2026}",
            // A keycap without U+FE0F is text.
            "1\u{20e3}",
            // CJK takes the slow path (lead bytes >= 0xE2) and finds nothing.
            "\u{6f22}\u{5b57}",
        ] {
            assert_eq!(
                ranges(text),
                Vec::<std::ops::Range<usize>>::new(),
                "{text:?}"
            );
        }
    }

    #[test]
    fn emoji_presentation_clusters_are_found_whole() {
        // U+2B1C (3 bytes), U+1F600 (4), with text around.
        assert_eq!(ranges("a\u{2b1c}b\u{1f600}"), vec![1..4, 5..9]);
        // U+2764 U+FE0F: emoji by its selector.
        assert_eq!(ranges("x\u{2764}\u{fe0f}"), vec![1..7]);
        // A keycap written with U+FE0F.
        assert_eq!(ranges("1\u{fe0f}\u{20e3}"), vec![0..7]);
        // A modifier sequence on a text-default base (U+261D, U+1F3FD).
        assert_eq!(ranges("\u{261d}\u{1f3fd}"), vec![0..7]);
        // A flag: two regional indicators, one cluster.
        assert_eq!(ranges("\u{1f1ef}\u{1f1f5}"), vec![0..8]);
        // Adjacent clusters merge into one range.
        assert_eq!(ranges("\u{2b1c}\u{2b1c}a"), vec![0..6]);
    }

    /// U+FE0F counts only after a base with the `Emoji` property.
    #[test]
    fn a_selector_after_a_non_emoji_base_is_text() {
        for text in [
            "\u{1d11e}\u{fe0f}",
            "\u{e01}\u{fe0f}",
            "A\u{fe0f}",
            "\u{416}\u{fe0f}",
        ] {
            assert_eq!(
                ranges(text),
                Vec::<std::ops::Range<usize>>::new(),
                "{text:?}"
            );
        }
        // (c) and U+2600 have the property: their VS16 sequences are emoji.
        assert_eq!(ranges("\u{a9}\u{fe0f}"), vec![0..5]);
        assert_eq!(ranges("\u{2600}\u{fe0f}"), vec![0..6]);
    }

    #[test]
    fn a_text_variation_selector_makes_a_cluster_text() {
        assert_eq!(ranges("\u{2b1c}\u{fe0e}\u{2b1c}"), vec![6..9]);
    }
}

/// The stack an emoji cluster is shaped with (#1204).
mod emoji_stack {
    use super::super::{emoji_stack, quote_family};
    use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, GenericFamily};
    use parley::style::{FontFamily, FontFamilyName};

    const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

    fn collection() -> Collection {
        let mut c = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        let mut reg = |name: &str| {
            c.register_fonts(
                Blob::new(std::sync::Arc::new(FACE)),
                Some(FontInfoOverride {
                    family_name: Some(name),
                    ..Default::default()
                }),
            )[0]
            .0
        };
        let (a, b, m) = (reg("SansA1204"), reg("Sans B 1204"), reg("MonoA1204"));
        c.set_generic_families(GenericFamily::SansSerif, [a, b].into_iter());
        c.set_generic_families(GenericFamily::Monospace, core::iter::once(m));
        c
    }

    fn list(stack: &str) -> Option<Vec<String>> {
        let family = FontFamily::Source(stack.to_owned().into());
        let out = emoji_stack(&mut collection(), &family)?;
        let FontFamily::List(names) = out else {
            panic!("a list: {out:?}");
        };
        Some(
            names
                .iter()
                .map(|n| match n {
                    FontFamilyName::Named(n) => quote_family(n).unwrap(),
                    FontFamilyName::Generic(g) => format!("{g:?}"),
                })
                .collect(),
        )
    }

    #[test]
    fn each_generic_is_its_primary_face_and_names_keep_their_place() {
        assert_eq!(
            list("X1204, sans-serif, 'Y 1204', monospace").unwrap(),
            vec![
                "\"X1204\"",
                "\"SansA1204\"",
                "\"Y 1204\"",
                "\"MonoA1204\"",
                // The generics stay behind the emoji face as coverage.
                "Emoji",
                "SansSerif",
                "Monospace",
            ]
        );
    }

    #[test]
    fn an_empty_generic_is_dropped_and_emoji_is_kept() {
        assert_eq!(
            list("cursive, emoji, sans-serif").unwrap(),
            vec!["Emoji", "\"SansA1204\"", "Emoji", "Cursive", "SansSerif"]
        );
        assert_eq!(list("cursive").unwrap(), vec!["Emoji", "Cursive"]);
    }

    #[test]
    fn a_stack_with_no_generic_but_emoji_is_left_alone() {
        assert_eq!(list("X1204, 'Y 1204'"), None);
        assert_eq!(list("X1204, emoji"), None);
    }
}
