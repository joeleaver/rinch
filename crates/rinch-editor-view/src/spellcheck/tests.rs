use super::*;
use rinch_spell::HunspellChecker;
use rinch_spell::runtime::SpellcheckConfig;

const AFF: &[u8] = include_bytes!("../../../rinch-spell/tests/fixtures/en_TEST.aff");
const DIC: &[u8] = include_bytes!("../../../rinch-spell/tests/fixtures/en_TEST.dic");

fn configure() -> spell::Session {
    spell::set_inline_jobs(true);
    spell::set_config(
        SpellcheckConfig::new()
            .checker(HunspellChecker::from_bytes("en_TEST", AFF, DIC).unwrap())
            .debounce_ms(0),
    );
    spell::session().unwrap()
}

/// The marked words, read off the document.
fn marked(h: &EditorHandle) -> Vec<String> {
    let st = h.spell_state().unwrap();
    h.with_state(|s| {
        st.marks
            .iter()
            .map(|&(a, b)| {
                let mut out = String::new();
                s.doc.nodes_between(a, b, &mut |n, at, _| {
                    if let Some(t) = n.text() {
                        let (from, to) = (a.max(at) - at, b.min(at + n.text_len()) - at);
                        out.extend(t.chars().skip(from).take(to - from));
                    }
                    true
                });
                out
            })
            .collect()
    })
}

/// Insert `text` at `pos`, as an app's edit.
fn insert(h: &EditorHandle, pos: usize, text: &str) {
    assert!(h.update(|s| {
        let node = s.schema().text(text).unwrap();
        let mut tr = s.tr();
        tr.replace_with(pos, pos, rinch_editor_core::Fragment::from_node(node))
            .unwrap();
        Some(tr)
    }));
}

/// A focused editor marks its misspelled words, in every paragraph.
#[test]
fn a_focus_marks_the_whole_document() {
    let session = configure();
    let h = crate::create_editor();
    h.load_html("<p>helo the wrld</p><p>a cta</p>");
    assert!(marked(&h).is_empty());
    h.spell_meta(SpellMeta::Activate);
    h.spell_check(&session);
    assert_eq!(marked(&h), ["helo", "wrld", "cta"]);
}

/// The menu's questions and answers (#2862, stage 3): the mark under a
/// position, ends included, and "Add to dictionary" dropping that word's
/// marks in every editor at once while the other words stay marked.
#[test]
fn add_to_dictionary_drops_the_word_in_every_editor() {
    configure();
    let a = crate::create_editor();
    a.load_html("<p>the helo wrld helo</p>");
    let b = crate::create_editor();
    b.load_html("<p>a helo</p>");
    a.spell_user_focus();
    b.spell_user_focus();
    assert_eq!(marked(&a), ["helo", "wrld", "helo"]);
    assert_eq!(marked(&b), ["helo"]);

    // "the helo": the word is positions 5..9 (paragraph opens at 0).
    let m = a.misspelling_at(Pos(7)).unwrap();
    assert_eq!((m.from, m.to, m.word.as_str()), (Pos(5), Pos(9), "helo"));
    assert_eq!(a.misspelling_at(Pos(9)).unwrap().from, Pos(5), "its end");
    assert_eq!(a.misspelling_at(Pos(3)), None, "a correct word");

    assert!(spell::add_to_dictionary("helo"));
    assert_eq!(marked(&a), ["wrld"]);
    assert!(marked(&b).is_empty());
    assert_eq!(a.misspelling_at(Pos(7)), None);
}

/// The marks map through edits that do not touch them: text inserted
/// before them, in another paragraph, a whole paragraph added above. An
/// edit of the word itself drops its mark at once and puts it on the
/// dirty list; the next check re-marks only what is still wrong.
#[test]
fn marks_survive_unrelated_transactions() {
    let session = configure();
    let h = crate::create_editor();
    h.load_html("<p>helo the wrld</p><p>a cta</p>");
    h.spell_meta(SpellMeta::Activate);
    h.spell_check(&session);
    assert_eq!(marked(&h), ["helo", "wrld", "cta"]);

    // Typed at the start of the second paragraph: "the " (all correct).
    let second = h.with_state(|s| s.doc.child(0).node_size()) + 1;
    insert(&h, second, "the ");
    assert_eq!(
        marked(&h),
        ["helo", "wrld", "cta"],
        "a mark moved off its word"
    );
    // Typed space after "wrld" keeps its mark.
    let after_wrld = 1 + "helo the wrld".chars().count();
    insert(&h, after_wrld, " ");
    assert_eq!(marked(&h), ["helo", "wrld", "cta"]);
    // Fix "helo": its mark goes at once.
    insert(&h, 4, "l");
    assert_eq!(marked(&h), ["wrld", "cta"]);
    let dirty = h.spell_state().unwrap().dirty;
    assert!(!dirty.is_empty());
    h.spell_check(&session);
    assert_eq!(marked(&h), ["wrld", "cta"]);
}

/// A result for a document that changed since it was taken is dropped.
#[test]
fn a_stale_result_is_dropped() {
    configure();
    let h = crate::create_editor();
    h.load_html("<p>helo</p>");
    h.spell_meta(SpellMeta::Activate);
    let generation = h.spell_state().unwrap().generation;
    insert(&h, 1, "x");
    h.spell_meta(SpellMeta::Result {
        generation,
        checked: vec![(1, 5)],
        found: vec![(1, 5)],
        upto: None,
    });
    assert!(marked(&h).is_empty(), "a stale result was applied");
}

/// Without a configuration the plugin is not installed at all.
#[test]
fn no_configuration_no_plugin() {
    spell::clear_config();
    let h = crate::create_editor();
    assert!(h.spell_state().is_none());
    h.spell_user_focus();
}

/// `spellcheck="false"` on the container or an ancestor turns it off.
#[test]
fn the_container_attribute_is_inherited() {
    let session = configure();
    let _ = session;
    let doc = std::rc::Rc::new(std::cell::RefCell::new(
        rinch_core::dom::mock::MockDomDocument::new(),
    ));
    let body = rinch_core::dom::DomTree::body(&*doc.borrow());
    let mut scope = rinch_core::dom::RenderScope::new(doc.clone(), body);
    let wrap = scope.create_element("div");
    wrap.set_attribute("spellcheck", "false");
    let h = crate::create_editor();
    h.load_html("<p>helo</p>");
    let container = h.mount(&mut scope);
    wrap.append_child(&container);
    h.spell_user_focus();
    assert!(
        !h.spell_state().unwrap().activated,
        "checked under spellcheck=false"
    );
    container.set_attribute("spellcheck", "true");
    h.spell_user_focus();
    assert_eq!(marked(&h), ["helo"]);
}

/// Take the pending debounce timer, answering whether there was one.
fn take_timer(h: &EditorHandle) -> bool {
    match h.spell_driver(|d| d.timer.take()).flatten() {
        Some(t) => {
            rinch_core::timer::clear_timeout(t);
            true
        }
        None => false,
    }
}

/// Review of #2877: a check sent for one document must not land on the
/// next one `load_html` puts in, however many edits that one has had.
/// Red before: `init_state` restarted the generation at 0, so after as
/// many edits as the old generation the stale marks were applied.
#[test]
fn a_result_for_a_replaced_document_is_dropped() {
    configure();
    let h = crate::create_editor();
    h.load_html("<p>helo wrld</p>");
    h.spell_meta(SpellMeta::Activate);
    let stale = h.spell_state().unwrap().generation;
    h.load_html("<p>the cat and the dog</p>");
    h.spell_meta(SpellMeta::Activate);
    for _ in 0..stale.min(64) {
        insert(&h, 1, "a ");
        if h.spell_state().unwrap().generation == stale {
            break;
        }
    }
    h.spell_meta(SpellMeta::Result {
        generation: stale,
        checked: vec![(1, 10)],
        found: vec![(1, 5)],
        upto: None,
    });
    assert!(
        marked(&h).is_empty(),
        "the old document's result was applied"
    );
}

/// Review of #2877: every edit path arms the re-check, not only
/// `update`/typing. Red before: a command (Backspace, undo) left the word
/// dirty with no timer, so it was never checked again.
#[test]
fn a_command_and_an_undo_arm_the_recheck() {
    let session = configure();
    let h = crate::create_editor();
    h.load_html("<p>the wrld</p>");
    h.spell_meta(SpellMeta::Activate);
    h.spell_check(&session);
    assert_eq!(marked(&h), ["wrld"]);
    take_timer(&h);
    h.set_selection(rinch_editor_core::Selection::cursor(Pos(9)));
    assert!(h.command("deleteCharBackward"));
    assert!(marked(&h).is_empty(), "the edited word kept its mark");
    assert!(take_timer(&h), "Backspace armed no re-check");
    h.spell_check(&session);
    assert_eq!(marked(&h), ["wrl"]);
    assert!(h.command("undo"));
    assert!(take_timer(&h), "undo armed no re-check");
    h.spell_check(&session);
    assert_eq!(marked(&h), ["wrld"]);
}

/// Review of #2877: `spellcheck="false"` on a block's host element (as
/// inside a contenteditable in Chrome), and the plugin's node and mark
/// exclusions.
#[test]
fn blocks_and_marks_can_be_left_out() {
    let session = configure();
    let doc = std::rc::Rc::new(std::cell::RefCell::new(
        rinch_core::dom::mock::MockDomDocument::new(),
    ));
    let body = rinch_core::dom::DomTree::body(&*doc.borrow());
    let mut scope = rinch_core::dom::RenderScope::new(doc.clone(), body);
    let h = crate::create_editor();
    h.load_html("<p>helo</p><p>wrld</p>");
    let _container = h.mount(&mut scope);
    let second = h.with_state(|s| s.doc.child(0).node_size());
    h.block_host(second)
        .unwrap()
        .set_attribute("spellcheck", "false");
    h.spell_meta(SpellMeta::Activate);
    h.spell_check(&session);
    assert_eq!(marked(&h), ["helo"]);

    let schema = std::rc::Rc::new(rinch_editor_core::Schema::starter_kit());
    let mut plugins = rinch_editor_core::default_plugins();
    plugins.push(Rc::new(
        SpellcheckPlugin::new()
            .skip_nodes(["code_block"])
            .skip_marks(["code"]),
    ));
    let empty = crate::empty_doc(&schema);
    let h = EditorHandle::unmounted(schema, empty, plugins);
    h.load_html("<p>helo <code>wrld</code></p><pre><code>cta</code></pre><p>dgo</p>");
    h.spell_meta(SpellMeta::Activate);
    h.spell_check(&session);
    assert_eq!(marked(&h), ["helo", "dgo"]);
}

/// Review of #2877: a read-only editor shows no marks, and is checked
/// again when it is editable again.
#[test]
fn read_only_clears_the_marks_and_editable_brings_them_back() {
    let session = configure();
    let h = crate::create_editor();
    h.load_html("<p>helo</p>");
    h.spell_meta(SpellMeta::Activate);
    h.spell_check(&session);
    assert_eq!(marked(&h), ["helo"]);
    h.set_read_only(true);
    assert!(marked(&h).is_empty(), "a read-only editor kept its marks");
    h.set_read_only(false);
    assert_eq!(marked(&h), ["helo"]);
}

/// The web's path on this thread: slices of one piece each.
fn web_path(on: bool) {
    WEB_PATH.with(|w| w.set(on));
    ONE_CHUNK_SLICES.with(|w| w.set(on));
}

/// Run the pending slices as the browser would, one task each; answers
/// how many ran.
fn run_slices(h: &EditorHandle) -> u32 {
    let mut n = 0;
    while let Some(t) = h.spell_driver(|d| d.slice_timer.take()).flatten() {
        rinch_core::timer::clear_timeout(t);
        h.spell_slice();
        n += 1;
        assert!(n < 10_000, "the slices never end");
    }
    n
}

/// A document of `n` paragraphs, every third word misspelled, longer
/// than one piece each.
fn long_doc(n: usize) -> String {
    let line = "the cat and the dog helo ".repeat(30);
    (0..n)
        .map(|i| format!("<p>{line}wrld{i}x cta</p>"))
        .collect()
}

/// The web (#2862): the whole-document check of a long document runs in
/// many slices, each applied as it comes, and ends with what one
/// desktop check marks.
#[test]
fn the_web_checks_a_long_document_in_slices() {
    let session = configure();
    let html = long_doc(6);
    let desktop = crate::create_editor();
    desktop.load_html(&html);
    desktop.spell_meta(SpellMeta::Activate);
    desktop.spell_check(&session);
    let want = marked(&desktop);
    assert_eq!(want.len(), 6 * 31, "{want:?}");

    web_path(true);
    let h = crate::create_editor();
    h.load_html(&html);
    h.spell_meta(SpellMeta::Activate);
    h.spell_check(&session);
    assert!(
        marked(&h).is_empty(),
        "the first slice ran inside the press"
    );
    // One slice in: marks for the first piece only, the rest still dirty.
    assert!(
        h.spell_driver(|d| d.slice_timer.take())
            .flatten()
            .map(rinch_core::timer::clear_timeout)
            .is_some()
    );
    h.spell_slice();
    let first = marked(&h).len();
    assert!(first > 0 && first < want.len(), "{first}");
    assert!(!h.spell_state().unwrap().dirty.is_empty());
    let slices = run_slices(&h);
    assert!(slices > 6, "{slices} slices");
    assert_eq!(marked(&h), want);
    assert!(h.spell_state().unwrap().dirty.is_empty());
    web_path(false);
}

/// An edit between two slices drops the rest of that check; the words
/// already checked keep their marks and are not checked again, and the
/// edit's own check (after the pause) finishes the document.
#[test]
fn an_edit_between_slices_keeps_what_was_checked() {
    let session = configure();
    web_path(true);
    let h = crate::create_editor();
    h.load_html(&long_doc(4));
    h.spell_meta(SpellMeta::Activate);
    h.spell_check(&session);
    take_timer(&h);
    for _ in 0..3 {
        let t = h.spell_driver(|d| d.slice_timer.take()).flatten().unwrap();
        rinch_core::timer::clear_timeout(t);
        h.spell_slice();
    }
    let before = marked(&h);
    assert!(!before.is_empty());
    let dirty_start = h.spell_state().unwrap().dirty[0].0;
    assert!(dirty_start > 1, "nothing was taken off the dirty list");
    insert(&h, 1, "zzq ");
    // The edit armed its check; the rest of the old one goes.
    assert!(take_timer(&h), "the edit armed no check");
    assert_eq!(run_slices(&h), 1, "a stale slice was not dropped");
    assert_eq!(marked(&h), before, "marks moved off their words");
    h.spell_check(&session);
    run_slices(&h);
    web_path(false);
    let fresh = crate::create_editor();
    fresh.load_html(&long_doc(4).replacen("<p>", "<p>zzq ", 1));
    fresh.spell_meta(SpellMeta::Activate);
    fresh.spell_check(&session);
    let want = marked(&fresh);
    assert_eq!(want[0], "zzq");
    assert_eq!(marked(&h), want);
}

/// The web (#2862): with no dictionaries of the app's, an editor has no
/// plugin and does nothing; when they arrive, the plugin joins with the
/// undo history kept, and an editor the user already pressed in is
/// checked.
#[test]
fn dictionaries_that_arrive_later_install_the_checker() {
    spell::set_inline_jobs(true);
    spell::set_config(SpellcheckConfig {
        dictionaries: spell::Dictionaries::None,
        ..SpellcheckConfig::default()
    });
    web_path(true);
    let h = crate::create_editor();
    h.load_html("<p>the cat</p>");
    assert!(
        h.spell_state().is_none(),
        "a plugin with nothing to check against"
    );
    insert(&h, 8, " helo");
    h.spell_user_focus();
    assert!(h.spell_state().is_none());

    configure();
    assert!(
        h.spell_state().is_some(),
        "the arriving dictionaries installed nothing"
    );
    run_slices(&h);
    assert_eq!(marked(&h), ["helo"]);
    assert!(h.command("undo"), "the undo history was lost");
    web_path(false);
}

/// Review of #2930: an editor made before the app configured anything at
/// all (a handle made before `App::run`, an island whose app configures
/// after its fetch) is checked once dictionaries arrive. Red before: no
/// listener was registered without a configuration, and the first
/// `set_config` told no listener.
#[test]
fn an_editor_made_before_any_configuration_is_checked_later() {
    spell::set_inline_jobs(true);
    spell::clear_config();
    web_path(true);
    let h = crate::create_editor();
    h.load_html("<p>helo the wrld</p>");
    h.spell_user_focus();
    assert!(h.spell_state().is_none());
    configure();
    assert!(
        h.spell_state().is_some(),
        "the dictionaries installed nothing"
    );
    run_slices(&h);
    assert_eq!(marked(&h), ["helo", "wrld"]);
    web_path(false);
}

/// The slice settings are the app's: a smaller piece makes more slices.
#[test]
fn the_slice_settings_are_the_apps() {
    spell::set_inline_jobs(true);
    let count = |chunk: usize| {
        spell::set_config(
            SpellcheckConfig::new()
                .checker(HunspellChecker::from_bytes("en_TEST", AFF, DIC).unwrap())
                .debounce_ms(0)
                .slice_chunk_bytes(chunk),
        );
        let session = spell::session().unwrap();
        let h = crate::create_editor();
        h.load_html(&long_doc(2));
        h.spell_meta(SpellMeta::Activate);
        h.spell_check(&session);
        run_slices(&h)
    };
    web_path(true);
    let (big, small) = (count(4096), count(64));
    assert!(small > big * 4, "{small} slices of 64 bytes, {big} of 4096");
    web_path(false);
}
