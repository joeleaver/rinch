/// Chrome's fontconfig substitutes (#2336), on bare collections with a
/// stand-in for fontconfig: host-independent. The fontconfig query itself
/// is pinned by `tests/fontconfig_metric_aliases_2336.rs`.
mod system_substitutes {
    use super::super::{SystemMatch, gated, memoized, metric_compatible, system_substitute};
    use crate::fonts::defaults::{FontDefaults, apply_generic_defaults_with};
    use crate::fonts::stack::finish_stack_with;
    use parley::fontique::{
        Blob, Collection, CollectionOptions, FamilyId, FontInfoOverride, GenericFamily,
    };

    const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

    fn answer(configured: &str, matched: &[&str]) -> SystemMatch {
        SystemMatch {
            configured: configured.to_owned(),
            matched: matched.iter().map(|m| (*m).to_owned()).collect(),
        }
    }

    #[test]
    fn chromes_metric_classes() {
        for (a, b) in [
            ("Arial", "Liberation Sans"),
            ("Arial", "Arimo"),
            ("liberation sans", "ARIAL"),
            ("Times New Roman", "Tinos"),
            ("Times New Roman", "Liberation Serif"),
            ("Courier New", "Cousine"),
            ("Liberation Mono", "Courier New"),
            ("Calibri", "Carlito"),
            ("Cambria", "Caladea"),
            ("Symbol", "Symbol Neu"),
            ("MS PGothic", "Noto Sans CJK JP"),
            (
                "\u{ff2d}\u{ff33} \u{ff30}\u{30b4}\u{30b7}\u{30c3}\u{30af}",
                "MS PGothic",
            ),
            ("MS PMincho", "Noto Serif CJK JP"),
            ("Simhei", "Noto Sans CJK SC"),
        ] {
            assert!(metric_compatible(a, b), "{a} ~ {b}");
        }
        for (a, b) in [
            // Not in the same class.
            ("Arial", "Liberation Serif"),
            ("Times New Roman", "Arimo"),
            ("Courier New", "Liberation Sans"),
            // Not in Chrome's table, though fontconfig aliases them.
            ("Helvetica", "Liberation Sans"),
            ("Times", "Liberation Serif"),
            ("Georgia", "Gelasio"),
            ("Tahoma", "DejaVu Sans"),
            // A family in no class is no one's replacement, even its own.
            ("Tahoma", "Tahoma"),
            // As in Skia, a name in two classes is judged by its first:
            // Noto Serif CJK JP is MS PMincho's, so not MS Mincho's.
            ("MS Mincho", "Noto Serif CJK JP"),
        ] {
            assert!(!metric_compatible(a, b), "{a} !~ {b}");
        }
    }

    #[test]
    fn chrome_accepts_a_match_only_for_these_three_reasons() {
        // A metric-compatible replacement.
        let arial = answer("Arial", &["Liberation Sans"]);
        assert_eq!(system_substitute("Arial", &arial), Some("Liberation Sans"));
        // Any of the match's names counts.
        let two = answer("Arial", &["Something", "Arimo"]);
        assert_eq!(system_substitute("Arial", &two), Some("Arimo"));
        // The family the configuration put first (a prepended alias).
        let prepended = answer("DejaVu Serif", &["DejaVu Serif"]);
        assert_eq!(system_substitute("Probe", &prepended), Some("DejaVu Serif"));
        // The name itself.
        let itself = answer("Other", &["probe"]);
        assert_eq!(system_substitute("Probe", &itself), Some("probe"));
        // Not fontconfig's best guess: an appended alias, a fontconfig
        // alias outside Chrome's table, a replacement that is missing.
        let appended = answer("Probe", &["DejaVu Serif"]);
        assert_eq!(system_substitute("Probe", &appended), None);
        let helvetica = answer("Helvetica", &["Nimbus Sans"]);
        assert_eq!(system_substitute("Helvetica", &helvetica), None);
        let calibri = answer("Calibri", &["Noto Sans"]);
        assert_eq!(system_substitute("Calibri", &calibri), None);
        // `sans`, `serif` and `monospace` as names accept anything.
        let mono = answer("monospace", &["DejaVu Sans Mono"]);
        for name in ["Monospace", "sans", "SERIF", ""] {
            assert_eq!(system_substitute(name, &mono), Some("DejaVu Sans Mono"));
        }
        assert_eq!(system_substitute("Arial", &answer("Arial", &[])), None);
    }

    fn register(collection: &mut Collection, name: &str) -> FamilyId {
        collection.register_fonts(
            Blob::new(std::sync::Arc::new(FACE)),
            Some(FontInfoOverride {
                family_name: Some(name),
                ..Default::default()
            }),
        )[0]
        .0
    }

    /// A host with Liberation and Nimbus but no msttcorefonts, and a
    /// stand-in for its fontconfig: the answers fontconfig gave for these
    /// names on such a host (`FcFontMatch`, Chrome's query).
    fn liberation_host() -> Collection {
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        let sans = register(&mut collection, "Sans2336");
        let serif = register(&mut collection, "Serif2336");
        for name in [
            "Liberation Sans",
            "Liberation Serif",
            "Liberation Mono",
            "Nimbus Sans",
            "Nimbus Roman",
            "Noto Sans CJK JP",
        ] {
            register(&mut collection, name);
        }
        collection.set_generic_families(GenericFamily::SansSerif, core::iter::once(sans));
        collection.set_generic_families(GenericFamily::Serif, core::iter::once(serif));
        collection
    }

    fn fontconfig(_: &mut Collection, name: &str) -> Option<SystemMatch> {
        let (configured, matched) = match name.to_ascii_lowercase().as_str() {
            "arial" | "arimo" => ("Arial", "Liberation Sans"),
            "times new roman" => ("Times New Roman", "Liberation Serif"),
            "courier new" => ("Courier New", "Liberation Mono"),
            "helvetica" => ("Helvetica", "Nimbus Sans"),
            "times" => ("Times", "Nimbus Roman"),
            "ms pgothic" => ("MS PGothic", "Noto Sans CJK JP"),
            // Everything else falls to fontconfig's sans face.
            _ => return Some(answer(name, &["Sans2336"])),
        };
        Some(answer(configured, &[matched]))
    }

    fn finish(collection: &mut Collection, stack: &str, defaults: &FontDefaults) -> String {
        finish_stack_with(collection, stack, defaults, &mut fontconfig)
            .unwrap_or_else(|| stack.to_owned())
    }

    #[test]
    fn a_missing_family_is_drawn_in_its_metric_replacement_in_place() {
        let mut host = liberation_host();
        let chrome = FontDefaults::default();
        for (stack, finished) in [
            ("Arial, Tahoma2336", r#""Liberation Sans", "Tahoma2336""#),
            ("Arimo, Tahoma2336", r#""Liberation Sans", "Tahoma2336""#),
            ("'Times New Roman', x", r#""Liberation Serif", "x""#),
            ("'Courier New', x", r#""Liberation Mono", "x""#),
            ("'MS PGothic', x", r#""Noto Sans CJK JP", "x""#),
            // Helvetica: fontconfig's Nimbus Sans is not acceptable, so
            // Chrome tries the alternate, Arial, and takes its match.
            (
                "Helvetica, Tahoma2336",
                r#""Liberation Sans", "Tahoma2336""#,
            ),
            ("Times, x", r#""Liberation Serif", "x""#),
            // Past the first family that resolves, a missing family is
            // replaced too: a character the first lacks reaches it.
            ("Sans2336, Arial", r#""Sans2336", "Liberation Sans""#),
            // An installed family is left alone.
            (
                "'Liberation Sans', Arial",
                r#""Liberation Sans", "Liberation Sans""#,
            ),
            ("Sans2336, x", "Sans2336, x"),
        ] {
            assert_eq!(finish(&mut host, stack, &chrome), finished, "{stack}");
        }
    }

    #[test]
    fn fontconfig_is_asked_once_per_missing_name() {
        // Review of #2349: each `FcFontMatch` is about 0.9 ms, and mail
        // stacks repeat the same missing names in many stacks. Two stacks
        // sharing names ask each name once, a negative answer included,
        // whatever its case; clearing the stack cache asks again.
        crate::fonts::set_font_defaults(FontDefaults::default());
        let mut host = liberation_host();
        let asked = std::cell::RefCell::new(Vec::<String>::new());
        let counting = |c: &mut Collection, name: &str| {
            asked.borrow_mut().push(name.to_owned());
            fontconfig(c, name)
        };
        let defaults = FontDefaults::default();
        let mut matcher = gated(&defaults, memoized(counting));
        for stack in [
            "'Segoe UI', 'Helvetica Neue', Arial, sans-serif",
            "'helvetica neue', -apple-system, 'Segoe UI', Arial",
        ] {
            finish_stack_with(&mut host, stack, &defaults, &mut matcher);
        }
        let mut names: Vec<String> = asked.borrow().iter().map(|n| n.to_lowercase()).collect();
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(
            all,
            names.len(),
            "a name was asked twice: {:?}",
            asked.borrow()
        );
        assert_eq!(
            names,
            ["-apple-system", "arial", "helvetica neue", "segoe ui"]
        );
        // The answers are the same as unmemoized.
        assert_eq!(
            finish_stack_with(&mut host, "Arial, 'Segoe UI'", &defaults, &mut matcher),
            Some(r#""Liberation Sans", "Segoe UI""#.to_owned())
        );
        assert_eq!(asked.borrow().len(), all);
        drop(matcher);
        crate::fonts::set_font_defaults(FontDefaults::default());
        let mut matcher = gated(&defaults, memoized(counting));
        finish_stack_with(&mut host, "Arial, 'Segoe UI'", &defaults, &mut matcher);
        assert_eq!(asked.borrow().len(), all + 2);
    }

    #[test]
    fn the_substitute_comes_before_the_alternate() {
        // Blink asks for the alternate only when the name itself finds
        // nothing, and on Linux finding the name includes fontconfig's
        // acceptable match: with Helvetica and Liberation Sans installed
        // and no Arial, Arial is Liberation Sans, not Helvetica.
        let mut host = liberation_host();
        register(&mut host, "Helvetica");
        assert_eq!(
            finish(&mut host, "Arial, x", &FontDefaults::default()),
            r#""Liberation Sans", "x""#
        );
    }

    #[test]
    fn an_unacceptable_match_falls_through_to_the_next_family() {
        let mut host = liberation_host();
        let chrome = FontDefaults::default();
        // fontconfig answers Sans2336 for Calibri; Chrome moves on.
        assert_eq!(
            finish(&mut host, "Calibri, sans-serif", &chrome),
            "Calibri, sans-serif"
        );
        // A stack of such names ends in the default font, Times New
        // Roman, which is Liberation Serif here (Chrome 156).
        assert_eq!(
            finish(&mut host, "Oswald", &chrome),
            r#"Oswald, "Liberation Serif""#
        );
    }

    #[test]
    fn the_app_can_turn_system_substitutes_off() {
        let mut host = liberation_host();
        for (defaults, arial, oswald) in [
            (
                FontDefaults::default(),
                r#""Liberation Sans", "x""#,
                r#"Oswald, "Liberation Serif""#,
            ),
            // Off: Arial is missing, so the list ends in the default
            // font, and with no Times New Roman that is the sans face.
            (
                FontDefaults::default().with_system_substitutes(false),
                r#"Arial, x, "Sans2336""#,
                r#"Oswald, "Sans2336""#,
            ),
        ] {
            let mut matcher = gated(&defaults, fontconfig);
            for (stack, finished) in [("Arial, x", arial), ("Oswald", oswald)] {
                let got = finish_stack_with(&mut host, stack, &defaults, &mut matcher)
                    .unwrap_or_else(|| stack.to_owned());
                assert_eq!(got, finished, "{stack}, {}", defaults.system_substitutes);
            }
        }
    }

    #[test]
    fn the_generic_defaults_take_their_substitutes() {
        let mut host = liberation_host();
        let sans = host.generic_families(GenericFamily::SansSerif).next();
        let serif = host.generic_families(GenericFamily::Serif).next();
        apply_generic_defaults_with(&mut host, &FontDefaults::default(), &mut fontconfig);
        let head = |host: &mut Collection, g| {
            let id = host.generic_families(g).next().unwrap();
            host.family_name(id).unwrap().to_owned()
        };
        // Chrome's `serif` (Times New Roman) and `sans-serif` (Arial) on
        // this host: Liberation Serif and Liberation Sans (Chrome 156).
        assert_eq!(head(&mut host, GenericFamily::Serif), "Liberation Serif");
        assert_eq!(head(&mut host, GenericFamily::SansSerif), "Liberation Sans");
        assert_eq!(host.generic_families(GenericFamily::Serif).nth(1), serif);
        assert_eq!(host.generic_families(GenericFamily::SansSerif).nth(1), sans);
    }
}
