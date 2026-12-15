//! The menu opened from the keyboard.

use super::*;

// ── The keyboard path ───────────────────────────────────────────────────────

/// The menu key and Shift+F10 make the browser fire `contextmenu` at the
/// focused element — the capture textarea — and open the menu at its box,
/// which used to be the viewport's top-left corner. On that key the textarea
/// is parked with its left edge at the caret — Chrome opens a keyboard menu at
/// the focused box's left edge (measured) — so the menu opens at the caret; the
/// key itself is left to the browser. Kills: not parking on the key; consuming
/// the key; a box centred on the caret (the menu opened 15px left of it).
#[page_test]
async fn the_menu_key_parks_the_textarea_at_the_caret() {
    let f = Fixture::mount();
    f.focus_at(f.point(0, 1));
    f.handle.set_selection(Selection::cursor(Pos(21)));
    // Where the caret is: paragraph 2, before character 3.
    let (_, cy) = f.point(1, 3);
    let cx = caret_x(&f.paragraph(1), 3);
    let (right_of_caret, left_of_caret) = ((cx + 6.0, cy), (cx - 6.0, cy));
    let ta = f.capture();
    assert!(
        !is_capture(&under(right_of_caret.0, right_of_caret.1)),
        "positive control: nothing parked before the key"
    );

    for key in ["ContextMenu", "F10"] {
        let ev = key_event(&ta, "keydown", key, key == "F10");

        assert!(
            !ev.default_prevented(),
            "{key}: the key must reach the browser, which is what opens the menu"
        );
        assert!(
            !key_event(&ta, "keyup", key, key == "F10").default_prevented(),
            "{key}: and so must its release"
        );
        let hit = under(right_of_caret.0, right_of_caret.1);
        assert!(
            is_capture(&hit),
            "{key}: the textarea is parked at the caret, found <{}>",
            hit.tag_name()
        );
        let left = ta.get_bounding_client_rect().x() as f32;
        assert!(
            (left - cx).abs() <= 1.0,
            "{key}: the box starts at the caret (x {cx}), not around it (x {left})"
        );
        assert!(
            !is_capture(&under(left_of_caret.0, left_of_caret.1)),
            "{key}: nothing left of the caret is covered"
        );
        // The browser's `contextmenu` for the key, at the textarea.
        mouse_on(&hit, "contextmenu", right_of_caret.0, right_of_caret.1, 0);
        sleep(150).await;
        assert!(
            !is_capture(&under(right_of_caret.0, right_of_caret.1)),
            "{key}: and back off-screen after the dispatch"
        );
    }
    f.teardown();
}

/// The menu key and Shift+F10 under an app's `data-oncontextmenu` open the app's
/// menu, as a right-click there does: the handler is dispatched with its click
/// context at the caret, the key is prevented so the browser opens no menu of
/// its own — and so is the menu key's release, where Windows opens it (by
/// reading Chromium) — and nothing is parked. The handler hears that the
/// keyboard opened it (`context_menu_from_keyboard`, #3386). Kills: not
/// dispatching the handler; leaving the key to the browser; leaving the menu
/// key's release to it; a click context that is not the caret; a handler told
/// the pointer opened it.
#[page_test]
fn the_menu_key_under_an_apps_context_menu_handler_opens_the_apps_menu() {
    let f = Fixture::mount_with(true);
    f.focus_at(f.point(0, 1));
    f.handle.set_selection(Selection::cursor(Pos(21)));
    let (_, cy) = f.point(1, 3);
    let cx = caret_x(&f.paragraph(1), 3);
    let probe = (cx + 6.0, cy);
    let ta = f.capture();

    for (i, (key, shift)) in [("ContextMenu", false), ("F10", true)]
        .into_iter()
        .enumerate()
    {
        let ev = key_event(&ta, "keydown", key, shift);

        assert_eq!(
            f.app_menu.get(),
            i as u32 + 1,
            "{key}: the app's handler is dispatched"
        );
        assert!(
            ev.default_prevented(),
            "{key}: the key is prevented, so the browser opens no menu of its own"
        );
        assert!(
            f.app_menu_keyboard.get(),
            "{key}: the handler hears that the keyboard opened it (#3386)"
        );
        let (mx, my) = f.app_menu_at.get();
        assert!(
            (mx - cx).abs() <= 1.0 && (my - cy).abs() <= 12.0,
            "{key}: the handler's click context is the caret ({cx}, {cy}), got ({mx}, {my})"
        );
        assert!(
            !is_capture(&under(probe.0, probe.1)),
            "{key}: nothing is parked at the caret"
        );
        assert!(
            !ta.value().starts_with(SENTINEL),
            "{key}: and no menu cycle took the field, got {:?}",
            ta.value()
        );
        let up = key_event(&ta, "keyup", key, shift);
        if key == "ContextMenu" {
            assert!(
                up.default_prevented(),
                "the menu key's release is prevented too"
            );
        }
    }
    f.teardown();
}

/// Select All in a document that ends with a horizontal rule leaves the head
/// after the rule, where there is neither a caret rect nor a node outline. The
/// menu key parks at the editor's own box then, with the field carrying the
/// selection, rather than parking nothing. Kills: no editor-box fallback.
#[page_test]
fn the_menu_key_parks_at_the_editor_with_neither_a_caret_nor_an_outline() {
    let f = Fixture::mount_content(ENDS_WITH_RULE, false);
    f.focus_at(f.point(0, 2));
    assert!(f.handle.command("selectAll"));
    let sel = f.handle.selection();
    assert!(
        !sel.is_empty(),
        "precondition: everything is selected, got {sel:?}"
    );
    let outline_shown = document()
        .query_selector("[data-pm-editor] [data-pm-selected]")
        .unwrap()
        .is_some_and(|el| el.get_bounding_client_rect().width() > 0.0);
    assert!(!outline_shown, "precondition: no node outline");
    let editor = document()
        .query_selector("[data-pm-editor]")
        .unwrap()
        .expect("the editor");
    let r = editor.get_bounding_client_rect();
    let probe = ((r.x() + 6.0) as f32, (r.y() + 6.0) as f32);
    assert!(
        !is_capture(&under(probe.0, probe.1)),
        "positive control: nothing parked at the editor's corner before the key"
    );
    let ta = f.capture();

    let ev = key_event(&ta, "keydown", "ContextMenu", false);

    assert!(!ev.default_prevented());
    let hit = under(probe.0, probe.1);
    assert!(
        is_capture(&hit),
        "parked at the editor's box, found <{}>",
        hit.tag_name()
    );
    let (start, end) = selection_span(&ta);
    assert!(
        end > start,
        "the field carries the selection for Copy, got {start}..{end}"
    );
    f.teardown();
}

/// A selected horizontal rule has no caret to park at. The menu key parks at the
/// rule's selection box instead, with the field carrying the selection, so the
/// menu's Copy acts on the rule — rather than opening at the page's corner over an
/// empty field with Copy greyed out. Kills: parking nothing without a caret rect.
#[page_test]
fn the_menu_key_parks_at_a_selected_rule_that_has_no_caret() {
    let f = Fixture::mount_content(RULE, false);
    f.focus_at(f.point(0, 2));
    let hr = rule();
    let at = centre(&hr);
    mouse("mousedown", at.0, at.1, 0);
    mouse("mouseup", at.0, at.1, 0);
    let sel = f.handle.selection();
    assert_eq!(
        (sel.from(), sel.to()),
        (Pos(RULE_AT), Pos(RULE_AT + 1)),
        "precondition: a press on the rule node-selects it, got {sel:?}"
    );
    let outline = document()
        .query_selector("[data-pm-editor] [data-pm-selected]")
        .unwrap()
        .expect("precondition: the node-selection outline");
    let r = outline.get_bounding_client_rect();
    let probe = ((r.x() + 6.0) as f32, (r.y() + r.height() / 2.0) as f32);
    let ta = f.capture();

    let ev = key_event(&ta, "keydown", "ContextMenu", false);

    assert!(!ev.default_prevented());
    let hit = under(probe.0, probe.1);
    assert!(
        is_capture(&hit),
        "parked at the rule's box, found <{}>",
        hit.tag_name()
    );
    let (start, end) = selection_span(&ta);
    assert!(
        end > start,
        "the field carries the node selection for Copy, got {start}..{end}"
    );
    f.teardown();
}

/// A node outline that was shown and then cleared must not be
/// read back as a live one. Node-select the rule, then Select All (the overlay
/// pass clears the outline, and the head after the rule has no caret rect): the
/// menu key must park at the editor's own box, as when no outline was ever
/// shown, not at the cleared outline's stale box. Kills: hiding the outline
/// with `visibility` while `menu_key_anchor` filters it on its client rect alone.
#[page_test]
fn a_cleared_node_outline_is_not_a_menu_key_anchor() {
    let f = Fixture::mount_content(ENDS_WITH_RULE, false);
    f.focus_at(f.point(0, 2));
    let hr = rule();
    let at = centre(&hr);
    mouse("mousedown", at.0, at.1, 0);
    mouse("mouseup", at.0, at.1, 0);
    let shown = document()
        .query_selector("[data-pm-editor] [data-pm-selected]")
        .unwrap()
        .is_some_and(|el| el.get_bounding_client_rect().width() > 0.0);
    assert!(shown, "positive control: the rule's node outline was shown");
    assert!(f.handle.command("selectAll"));
    // The overlay pass a frame runs: a text selection clears the node outline.
    f.handle.update_caret();
    let editor = document()
        .query_selector("[data-pm-editor]")
        .unwrap()
        .expect("the editor");
    let r = editor.get_bounding_client_rect();
    let probe = ((r.x() + 6.0) as f32, (r.y() + 6.0) as f32);
    assert!(
        !is_capture(&under(probe.0, probe.1)),
        "positive control: nothing parked at the editor's corner before the key"
    );
    let ta = f.capture();

    let _ev = key_event(&ta, "keydown", "ContextMenu", false);

    let hit = under(probe.0, probe.1);
    assert!(
        is_capture(&hit),
        "parked at the editor's box, found <{}>",
        hit.tag_name()
    );
    f.teardown();
}
