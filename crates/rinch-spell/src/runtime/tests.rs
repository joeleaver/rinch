use super::*;

#[test]
fn attribute_states_follow_html() {
    assert_eq!(attribute_state(""), Some(true));
    assert_eq!(attribute_state("TRUE"), Some(true));
    assert_eq!(attribute_state("False"), Some(false));
    assert_eq!(attribute_state("no"), None);
    assert_eq!(attribute_state(" false"), None);
}

#[test]
fn nearest_state_wins_and_default_is_on() {
    // 0 ← 1 ← 2: the chain of parents.
    let states = [Some(false), None, None];
    let parent = |n: &usize| n.checked_sub(1);
    assert!(!resolve_inherited(2, parent, |n| states[*n]));
    let states = [Some(false), Some(true), None];
    assert!(resolve_inherited(2, parent, |n| states[*n]));
    let states = [None, None, None];
    assert!(resolve_inherited(2, parent, |n| states[*n]));
}

#[test]
fn prose_input_types() {
    for ty in [None, Some(""), Some("text"), Some("SEARCH"), Some("bogus")] {
        assert!(input_type_is_checked(ty), "{ty:?}");
    }
    for ty in ["password", "email", "url", "number", "tel", "Date"] {
        assert!(!input_type_is_checked(Some(ty)), "{ty}");
    }
}

#[test]
fn text_change_finds_the_differing_part() {
    assert_eq!(text_change("abc", "abc"), None);
    assert_eq!(text_change("helo wrld", "hello wrld"), Some((3, 3, 4)));
    assert_eq!(text_change("aaa", "aa"), Some((2, 3, 2)));
    assert_eq!(text_change("café x", "cafe x"), Some((3, 5, 4)));
    // Suffix and prefix never overlap.
    assert_eq!(text_change("abab", "ab"), Some((2, 4, 2)));
}

#[test]
fn marks_move_through_an_edit_and_the_edited_word_is_dropped() {
    // "helo wrld zzz" → "helo world zzz"
    let old = "helo wrld zzz";
    let new = "helo world zzz";
    let change = text_change(old, new).unwrap();
    let mut marks = vec![0..4, 5..9, 10..13];
    map_through_edit(&mut marks, change, new);
    assert_eq!(marks, vec![0..4, 11..14]);
    assert_eq!(&new[11..14], "zzz");
    assert_eq!(edit_region(new, change), 5..10);
    // A typed space checks no word; a letter after it, only its own.
    assert_eq!(edit_region("helo wrld ", (9, 9, 10)), 9..10);
    assert_eq!(edit_region("helo wrld z", (10, 10, 11)), 10..11);
    // A deletion joining two words checks the joined word.
    assert_eq!(edit_region("helowrld x", (4, 5, 4)), 0..8);

    // A space typed after a word, or before one, leaves it marked; a
    // letter typed onto it, or a deleted space joining two, does not.
    let mut marks = vec![0..4];
    map_through_edit(&mut marks, text_change("helo", "helo ").unwrap(), "helo ");
    assert_eq!(marks, vec![0..4]);
    let mut marks = vec![0..4];
    map_through_edit(&mut marks, text_change("helo", " helo").unwrap(), " helo");
    assert_eq!(marks, vec![1..5]);
    let mut marks = vec![0..4];
    map_through_edit(&mut marks, text_change("helo", "helos").unwrap(), "helos");
    assert!(marks.is_empty());
    let mut marks = vec![0..4, 5..9];
    map_through_edit(
        &mut marks,
        text_change("helo wrld", "helowrld").unwrap(),
        "helowrld",
    );
    assert!(marks.is_empty());
}

/// "Add to dictionary" (#2862, stage 3): the word goes into the shared
/// personal dictionary, whose listener the app saves from, and this
/// thread's mark holders hear of it at once. A word the app removes on
/// another thread wakes the host, and delivering it starts a new
/// generation and checks everything again.
#[test]
fn add_to_dictionary_reaches_the_app_and_the_marks() {
    use crate::{HunspellChecker, PersonalDictionary};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    const AFF: &[u8] = include_bytes!("../../tests/fixtures/en_TEST.aff");
    const DIC: &[u8] = include_bytes!("../../tests/fixtures/en_TEST.dic");
    let personal = Arc::new(PersonalDictionary::new());
    let saved = Arc::new(Mutex::new(Vec::new()));
    let saved_in = Arc::clone(&saved);
    personal.add_listener(move |change| saved_in.lock().unwrap().push(format!("{change:?}")));
    let checker = HunspellChecker::from_bytes("en_TEST", AFF, DIC)
        .unwrap()
        .with_personal_dictionary(Arc::clone(&personal));
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_in = Arc::clone(&wakes);
    set_change_wake(move || {
        wakes_in.fetch_add(1, Ordering::SeqCst);
    });

    // Nothing configured: nothing to add to.
    clear_config();
    assert!(!add_to_dictionary("helo"));

    set_config(SpellcheckConfig::new().checker(checker));
    let accepted = Rc::new(Cell::new(0));
    let rechecks = Rc::new(Cell::new(0));
    let (a, r) = (accepted.clone(), rechecks.clone());
    let words = on_words_accepted(move || a.set(a.get() + 1));
    let config = on_config_change(move || r.set(r.get() + 1));

    let s = super::session().unwrap();
    assert!(!s.loaded_checker().unwrap().check("helo"));
    assert!(add_to_dictionary("helo"));
    assert!(s.loaded_checker().unwrap().check("helo"));
    assert_eq!(accepted.get(), 1, "the marks are told at once");
    assert_eq!(rechecks.get(), 0);
    assert_eq!(*saved.lock().unwrap(), [r#"Added("helo")"#]);

    // The app removes it on another thread: a wake, then a full re-check
    // under a new generation once delivered on this one.
    let before = generation();
    let p = Arc::clone(&personal);
    std::thread::spawn(move || p.remove("helo")).join().unwrap();
    assert!(wakes.load(Ordering::SeqCst) >= 1);
    assert_eq!(rechecks.get(), 0, "not before delivery");
    deliver_changes();
    assert_eq!(rechecks.get(), 1);
    assert!(generation() > before);
    assert_eq!(super::session().unwrap().generation(), generation());
    deliver_changes();
    assert_eq!((accepted.get(), rechecks.get()), (1, 1), "delivered once");

    // A replaced configuration stops listening to the old checker.
    set_config(SpellcheckConfig::from(false));
    let r2 = rechecks.get();
    personal.add("again");
    deliver_changes();
    assert_eq!((accepted.get(), rechecks.get()), (1, r2));

    remove_words_listener(words);
    remove_config_listener(config);
    clear_config();
}

/// One suggestion thread, and a request superseded while it waited is
/// dropped unrun: three quick requests behind a slow one run the slow one
/// (already started) and the newest, never the middle one.
#[test]
fn suggestions_supersede_older_requests() {
    use crate::{HunspellChecker, SpellChecker};
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::time::Duration;

    struct Slow(HunspellChecker);
    impl SpellChecker for Slow {
        fn check(&self, w: &str) -> bool {
            self.0.check(w)
        }
        fn suggest(&self, w: &str, max: usize) -> Vec<String> {
            if w == "first" {
                std::thread::sleep(Duration::from_millis(300));
            }
            vec![format!("{w}/{max}")]
        }
        fn add_to_dictionary(&self, w: &str) {
            self.0.add_to_dictionary(w)
        }
        fn ignore(&self, w: &str) {
            self.0.ignore(w)
        }
        fn languages(&self) -> Vec<String> {
            self.0.languages()
        }
    }
    const AFF: &[u8] = include_bytes!("../../tests/fixtures/en_TEST.aff");
    const DIC: &[u8] = include_bytes!("../../tests/fixtures/en_TEST.dic");
    let checker: Arc<dyn SpellChecker> = Arc::new(Slow(
        HunspellChecker::from_bytes("en_TEST", AFF, DIC).unwrap(),
    ));
    set_inline_jobs(false);
    let (tx, rx) = mpsc::channel();
    for word in ["first", "middle", "last"] {
        let tx = tx.clone();
        suggest(Arc::clone(&checker), word.into(), 2, move |found| {
            let _ = tx.send(found);
        });
        if word == "first" {
            std::thread::sleep(Duration::from_millis(50)); // let it start
        }
    }
    drop(tx);
    let got: Vec<Vec<String>> = rx.iter().collect();
    assert_eq!(
        got,
        [vec!["first/2".to_string()], vec!["last/2".to_string()]]
    );
}

/// Chrome's choice: the platform where there is one, Hunspell where not,
/// either forced by the app.
#[test]
fn backends_resolve_to_engines() {
    use Engine::*;
    // (platform available, hunspell available) → Auto, Hunspell, Platform
    let table = [
        ((true, true), [Platform, Hunspell, Platform]),
        ((true, false), [Platform, Nothing, Platform]),
        ((false, true), [Hunspell, Hunspell, Nothing]),
        ((false, false), [Nothing, Nothing, Nothing]),
    ];
    for ((platform, hunspell), want) in table {
        let got = [Backend::Auto, Backend::Hunspell, Backend::Platform]
            .map(|b| b.engine(platform, hunspell));
        assert_eq!(got, want, "platform {platform}, hunspell {hunspell}");
    }
    assert_eq!(SpellcheckConfig::default().backend, Backend::Auto);
    assert!(SpellcheckConfig::default().add_to_system_dictionary);
    let c = SpellcheckConfig::new()
        .backend(Backend::Hunspell)
        .add_to_system_dictionary(false);
    assert_eq!(
        (c.backend, c.add_to_system_dictionary),
        (Backend::Hunspell, false)
    );
    // This build: Linux and Android have no platform checker.
    if cfg!(not(any(target_os = "macos", target_os = "windows"))) {
        assert_ne!(Backend::Auto.engine_here(), Platform);
        assert_eq!(Backend::Platform.engine_here(), Nothing);
    }
}

/// `Backend::Auto` falls back to Hunspell when the platform checker does
/// not start, or checks none of the languages (Chrome uses Hunspell for
/// what Windows cannot check); an unanswered language question keeps the
/// platform, and a forced `Backend::Platform` never falls back.
#[test]
fn auto_falls_back_to_hunspell_when_the_platform_has_nothing() {
    use crate::platform::{Native, PlatformChecker};
    use std::sync::Arc;

    struct Langs(Option<Vec<String>>);
    impl Native for Langs {
        fn languages(&self) -> Option<Vec<String>> {
            self.0.clone()
        }
        fn check_words(&self, words: Vec<String>) -> Vec<bool> {
            vec![true; words.len()]
        }
        fn suggest(&self, _: &str, _: usize) -> Vec<String> {
            Vec::new()
        }
        fn learn(&self, _: &str) {}
        fn unlearn(&self, _: &str) {}
    }
    let platform = |l: Option<&[&str]>| {
        Some(PlatformChecker::from_native(Arc::new(Langs(
            l.map(|l| l.iter().map(|s| s.to_string()).collect()),
        ))))
    };
    let hunspell = || -> Resolved { Some(Arc::new(crate::HunspellChecker::new())) };
    let kept = |r: Resolved| r.map(|c| c.languages());

    let r = platform_or_fallback(Backend::Auto, platform(Some(&["en_US"])), hunspell);
    assert_eq!(kept(r), Some(vec!["en_US".to_string()]));
    let mut fell = false;
    let r = platform_or_fallback(Backend::Auto, platform(Some(&[])), || {
        fell = true;
        hunspell()
    });
    assert!(fell && kept(r) == Some(Vec::new()), "Hunspell, no language");
    let mut fell = false;
    let _ = platform_or_fallback(Backend::Auto, None, || {
        fell = true;
        hunspell()
    });
    assert!(fell, "a platform checker that did not start");
    let mut fell = false;
    let r = platform_or_fallback(Backend::Auto, platform(None), || {
        fell = true;
        hunspell()
    });
    assert!(!fell && r.is_some(), "unknown languages keep the platform");
    let mut fell = false;
    let r = platform_or_fallback(Backend::Platform, platform(Some(&[])), || {
        fell = true;
        hunspell()
    });
    assert!(!fell && r.is_some(), "a forced platform is kept");
    let r = platform_or_fallback(Backend::Platform, None, hunspell);
    assert!(r.is_none());
}

/// The thread-hop tuning is configuration, defaulting to today's values.
#[test]
fn platform_timing_is_configurable() {
    let c = SpellcheckConfig::default();
    assert_eq!((c.main_thread_wait_ms, c.main_thread_slice_ms), (2000, 3));
    let c = SpellcheckConfig::new()
        .main_thread_wait_ms(500)
        .main_thread_slice_ms(8);
    assert_eq!((c.main_thread_wait_ms, c.main_thread_slice_ms), (500, 8));
    assert_eq!(
        crate::platform::PlatformOptions::default(),
        platform_options(&SpellcheckConfig::default())
    );
}

/// Forcing the platform where there is none settles at once: no session,
/// no checking thread, nothing marked.
#[test]
fn a_forced_platform_backend_without_a_platform_does_nothing() {
    if crate::platform::AVAILABLE {
        return;
    }
    set_config(SpellcheckConfig::new().backend(Backend::Platform));
    assert!(!is_active());
    assert!(super::session().is_none());
    clear_config();
}

/// A check asks the checker once for all the words of every range (a
/// platform engine answers a batch per hop), and marks what it rejects.
#[test]
fn a_check_asks_one_batch() {
    use crate::SpellChecker;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Batches(Mutex<Vec<Vec<String>>>);
    impl SpellChecker for Batches {
        fn check(&self, _: &str) -> bool {
            panic!("asked one word at a time")
        }
        fn check_batch(&self, words: &[&str]) -> Vec<bool> {
            self.0
                .lock()
                .unwrap()
                .push(words.iter().map(|w| w.to_string()).collect());
            words.iter().map(|w| !w.starts_with('x')).collect()
        }
        fn suggest(&self, _: &str, _: usize) -> Vec<String> {
            Vec::new()
        }
        fn add_to_dictionary(&self, _: &str) {}
        fn ignore(&self, _: &str) {}
        fn languages(&self) -> Vec<String> {
            Vec::new()
        }
    }
    let checker = Arc::new(Batches::default());
    set_config(SpellcheckConfig::new().shared_checker(checker.clone()));
    let text = "the xcat sat on xmat ok";
    let found = super::session()
        .unwrap()
        .check_ranges(text, &[0..8, 13..23]);
    let found: Vec<&str> = found.iter().map(|r| &text[r.clone()]).collect();
    assert_eq!(found, ["xcat", "xmat"]);
    assert_eq!(
        *checker.0.lock().unwrap(),
        [vec!["the", "xcat", "on", "xmat", "ok"]]
    );
    clear_config();
}

/// A checker bound to the calling thread (macOS's) suggests at once, on
/// that thread, even with the suggestion thread in use.
#[test]
fn a_main_thread_checker_suggests_on_the_calling_thread() {
    use crate::SpellChecker;
    use std::sync::Arc;
    use std::thread::ThreadId;

    struct Here;
    impl SpellChecker for Here {
        fn check(&self, _: &str) -> bool {
            true
        }
        fn suggest(&self, w: &str, _: usize) -> Vec<String> {
            vec![format!("{w}:{:?}", std::thread::current().id())]
        }
        fn add_to_dictionary(&self, _: &str) {}
        fn ignore(&self, _: &str) {}
        fn languages(&self) -> Vec<String> {
            Vec::new()
        }
        fn suggest_on_calling_thread(&self) -> bool {
            true
        }
    }
    set_inline_jobs(false);
    let me: ThreadId = std::thread::current().id();
    let got = Arc::new(std::sync::Mutex::new(None));
    let g = Arc::clone(&got);
    suggest(Arc::new(Here), "helo".into(), 3, move |s| {
        *g.lock().unwrap() = Some(s);
    });
    assert_eq!(
        got.lock().unwrap().take(),
        Some(vec![format!("helo:{me:?}")]),
        "answered before suggest returned, on this thread"
    );
}

#[test]
fn ranges_merge() {
    let mut r = vec![0..2, 5..7];
    add_range(&mut r, 2..5);
    assert_eq!(r, vec![0..7]);
    add_range(&mut r, 9..10);
    assert_eq!(r, vec![0..7, 9..10]);
}
