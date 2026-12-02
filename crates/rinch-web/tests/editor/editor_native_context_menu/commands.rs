//! What the menu's commands do: undo, cut, copy, paste, select all.

use super::*;

// ── Undo from the menu ──────────────────────────────────────────────────────

/// The menu's Undo fires `beforeinput` with `historyUndo` on the textarea. It
/// is the editor's undo, not the textarea's: the document reverts and the
/// field is left alone. Kills: mapping `historyUndo` to nothing.
#[page_test]
fn undo_from_the_menu_is_the_editors_undo() {
    let f = Fixture::mount();
    f.focus_at(f.point(1, 6));
    f.handle.set_selection(Selection::cursor(Pos(24)));
    assert!(f.handle.insert_text("!!"));
    assert_eq!(
        f.text(),
        "Hello world one|Second!! paragraph here",
        "positive control: the edit to undo"
    );

    f.right_press(f.point(1, 2));
    let ta = f.capture();
    let init = web_sys::InputEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_input_type("historyUndo");
    let ev = web_sys::InputEvent::new_with_event_init_dict("beforeinput", &init).unwrap();
    ta.dispatch_event(&ev).unwrap();

    assert!(
        ev.default_prevented(),
        "the textarea's own undo is cancelled"
    );
    assert_eq!(f.text(), "Hello world one|Second paragraph here");
    assert_eq!(
        ta.value(),
        "Second paragraph here",
        "the mirror follows the undo"
    );
    f.teardown();
}

/// The menu's Undo runs the page's undo stack, and Chrome (153, measured with a
/// trusted Undo command) dispatches `historyUndo` at the field that owns the
/// newest step — here an `<input>` typed into before the editor was focused —
/// not at the focused capture textarea. With the editor focused it is the
/// editor's undo. With that input itself focused, its own undo is left alone.
/// Kills: no guard for a history event aimed at another field; a guard that
/// ignores where focus is.
#[page_test]
fn undo_from_the_menu_aimed_at_another_field_is_the_editors_undo() {
    let f = Fixture::mount();
    let other: web_sys::HtmlInputElement = document()
        .create_element("input")
        .unwrap()
        .dyn_into()
        .unwrap();
    other.set_attribute(HOST_MARKER, "").unwrap();
    document().body().unwrap().append_child(&other).unwrap();
    let history = |target: &web_sys::Element| {
        let init = web_sys::InputEventInit::new();
        init.set_bubbles(true);
        init.set_cancelable(true);
        init.set_input_type("historyUndo");
        let ev = web_sys::InputEvent::new_with_event_init_dict("beforeinput", &init).unwrap();
        target.dispatch_event(&ev).unwrap();
        ev
    };

    f.focus_at(f.point(1, 6));
    f.handle.set_selection(Selection::cursor(Pos(24)));
    assert!(f.handle.insert_text("!!"));
    f.right_press(f.point(1, 2));
    let ev = history(other.as_ref());
    assert!(
        ev.default_prevented(),
        "the other field's undo is cancelled"
    );
    assert_eq!(
        f.text(),
        "Hello world one|Second paragraph here",
        "and the editor's edit is undone"
    );
    assert!(
        document().active_element().as_deref() == Some(f.capture().as_ref()),
        "focus stays in the editor"
    );
    // Focus moved to the input without a press (Tab, a script): the editor stays
    // the focused editor as far as rinch knows, and the input's own undo is its own.
    other.focus().unwrap();
    let ev = history(other.as_ref());
    assert!(
        !ev.default_prevented(),
        "a focused input keeps its own undo"
    );
    assert_eq!(
        f.text(),
        "Hello world one|Second paragraph here",
        "and the editor is not undone again"
    );
    other.remove();
    f.teardown();
}

// ── Cut / Copy ──────────────────────────────────────────────────────────────

/// Copy and Cut are offered only while the field under the menu has a
/// selection, and the mirror holds one textblock — so a selection spanning
/// two blocks used to be mirrored collapsed and the menu greyed both out.
/// Parked, the textarea carries a selection whenever the editor does, and the
/// `copy` / `cut` the menu fires are answered from the editor's selection,
/// both blocks of it. Kills: parking with a collapsed selection; answering
/// `copy` from the textarea's own contents.
#[page_test]
fn cut_and_copy_from_the_menu_act_on_the_editors_selection_across_blocks() {
    let f = Fixture::mount();
    f.focus_at(f.point(0, 1));
    // "world one" + "Second"
    f.handle
        .set_selection(Selection::text(Pos(WORLD.0), Pos(24)));
    let expected = "world one\nSecond";
    assert_eq!(
        f.handle.selection_clipboard().map(|(_, t)| t).as_deref(),
        Some(expected),
        "positive control: the model selection crosses the block boundary"
    );

    let at = f.point(0, 8);
    f.right_press(at);
    let ta = f.capture();
    let (start, end) = selection_span(&ta);
    assert!(
        end > start,
        "the field under the menu must carry a selection or Copy/Cut are greyed out, got {start}..{end}"
    );

    let dt = clipboard(&ta, "copy", None);
    assert_eq!(
        dt.get_data("text/plain").unwrap(),
        expected,
        "Copy puts the editor's selection on the clipboard, not the textarea's"
    );
    assert_eq!(
        f.text(),
        "Hello world one|Second paragraph here",
        "Copy edits nothing"
    );

    let dt = clipboard(&ta, "cut", None);
    assert_eq!(dt.get_data("text/plain").unwrap(), expected);
    assert_eq!(
        f.text(),
        "Hello  paragraph here",
        "Cut deletes the editor's selection"
    );
    assert!(f.handle.selection().is_empty());
    f.teardown();
}

// ── Paste ───────────────────────────────────────────────────────────────────

/// The menu's Paste fires `paste` on the focused textarea and lands at the
/// editor's selection, replacing it; afterwards the textarea mirrors the
/// caret's block again rather than the menu-cycle sentinel. Kills: not
/// ending the cycle on `paste` (the mirror stays stale).
#[page_test]
async fn paste_from_the_menu_replaces_the_editors_selection() {
    let f = Fixture::mount();
    f.focus_at(f.point(0, 1));
    f.handle
        .set_selection(Selection::text(Pos(WORLD.0), Pos(WORLD.1)));

    let at = f.point(0, 8);
    f.right_press(at);
    assert!(
        is_capture(&under(at.0, at.1)),
        "precondition: the menu was built for the textarea"
    );

    let ta = f.capture();
    clipboard(&ta, "paste", Some("planet"));
    assert_eq!(f.text(), "Hello planet one|Second paragraph here");

    sleep(150).await;
    assert_eq!(
        ta.value(),
        "Hello planet one",
        "after the cycle the textarea mirrors the caret's block again"
    );
    let (start, end) = selection_span(&ta);
    assert_eq!(
        (start, end),
        (12, 12),
        "with the caret mirrored after the pasted word"
    );
    f.teardown();
}

// ── Select All ──────────────────────────────────────────────────────────────

/// The browser's Select All selects the textarea's contents, which is one
/// block at most. Parked, the field carries a sentinel the editor's own writes
/// never select from offset 0, so a selection that spans the whole field
/// afterwards can only be the menu's Select All — and it becomes the editor's.
/// Kills: no sentinel (a same-block selection from the block start reads as
/// Select All), or reading the span at the wrong end.
#[page_test]
async fn select_all_from_the_menu_selects_the_whole_document() {
    let f = Fixture::mount();
    f.focus_at(f.point(1, 3));
    let at = f.point(1, 3);
    f.right_press(at);
    let ta = f.capture();
    assert!(
        document().active_element().as_deref() == Some(ta.as_ref()),
        "positive control: the menu's Select All acts on the focused textarea"
    );

    // What the menu's item does: select the focused field's whole contents.
    ta.select();

    sleep(600).await;
    let sel = f.handle.selection();
    assert_eq!(
        (sel.from(), sel.to()),
        (Pos(1), Pos(39)),
        "the editor's selection spans the whole document, got {sel:?}"
    );
    f.teardown();
}

/// A menu dismissed with nothing chosen leaves the editor as it was: the
/// selection unchanged, and the textarea back to mirroring the caret's block
/// with no sentinel in it. Kills: translating Select All without checking the
/// span; not restoring the mirror when the cycle ends.
#[page_test]
fn a_dismissed_menu_changes_nothing() {
    let f = Fixture::mount();
    f.focus_at(f.point(0, 1));
    f.handle
        .set_selection(Selection::text(Pos(WORLD.0), Pos(WORLD.1)));
    let at = f.point(0, 9);
    f.right_press(at);
    let ta = f.capture();
    assert!(
        ta.value().starts_with('\u{200b}'),
        "precondition: the sentinel is in the field"
    );

    // Escape closes the menu; the next key reaches the page.
    keydown(&ta, "Escape");

    assert_eq!(
        f.handle.selection(),
        Selection::text(Pos(WORLD.0), Pos(WORLD.1))
    );
    assert_eq!(
        ta.value(),
        "Hello world one",
        "the mirror is back, sentinel gone"
    );
    assert_eq!(selection_span(&ta), (6, 11), "with the selection mirrored");
    assert!(!is_capture(&under(at.0, at.1)), "and the textarea unparked");
    f.teardown();
}

/// The page hears of the menu's Select All only through the field's own `select`
/// / `selectionchange`, and a menu stays open as long as the user likes, so
/// nothing but the next real interaction may take the sentinel away. A Select
/// All chosen 5.6 s after the press — past the 5 s poll this used to run on —
/// still selects the whole document. Kills: any timer that ends the cycle; no
/// `select` / `selectionchange` listener.
#[page_test]
async fn select_all_chosen_long_after_the_menu_opened_still_selects_the_whole_document() {
    let f = Fixture::mount();
    let at = f.point(1, 3);
    f.focus_at(at);
    f.right_press(at);
    let ta = f.capture();

    sleep(5_600).await;
    assert!(
        ta.value().starts_with(SENTINEL),
        "the menu cycle still holds the field, got {:?}",
        ta.value()
    );
    ta.select();
    sleep(100).await;

    let sel = f.handle.selection();
    assert_eq!(
        (sel.from(), sel.to()),
        (Pos(1), Pos(39)),
        "a late Select All selects the whole document, got {sel:?}"
    );
    f.teardown();
}

/// A right-click on macOS also selects the word under the pointer — inside the
/// parked field, since that is what is under the pointer. With a caret and no
/// selection the field used to hold the sentinel alone, and a word selection of
/// that (measured in Chrome by double-clicking such a field, the same word
/// granularity: 0..1) is the whole field, which reads as Select All. The field
/// now ends with a sentinel too, so a word — one character at either end here —
/// never spans it. Unverified on a Mac. Kills: a sentinel at one end only.
#[page_test]
async fn a_word_selection_in_the_parked_field_is_never_select_all() {
    let f = Fixture::mount();
    let at = f.point(1, 3);
    f.focus_at(at);
    f.right_press(at);
    let ta = f.capture();
    let caret = f.handle.selection();
    assert!(caret.is_empty(), "precondition: a caret, no selection");
    let len = ta.value().encode_utf16().count() as u32;

    for (start, end) in [(0, 1), (len - 1, len)] {
        ta.set_selection_range(start, end).unwrap();
        // The `select` / `selectionchange` the browser queues for it.
        sleep(50).await;
        assert_eq!(
            f.handle.selection(),
            caret,
            "a selection of {start}..{end} in a field of {len} is not Select All"
        );
    }
    f.teardown();
}
