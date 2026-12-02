//! How the capture textarea is parked under a right press, and un-parked.

use super::*;

// ── Positioning ─────────────────────────────────────────────────────────────

/// At the right press the capture textarea goes under the pointer, so the
/// browser's `contextmenu` hit test — `elementFromPoint` at the press point —
/// finds an editable. Kills: a parked style that keeps `pointer-events: none`
/// (the textarea is under the point and still not hit), or one that does not
/// move it at all.
#[page_test]
fn a_right_press_parks_the_capture_textarea_under_the_pointer() {
    let f = Fixture::mount();
    let at = f.point(0, 8);
    f.focus_at(at);
    assert!(
        !is_capture(&under(at.0, at.1)),
        "positive control: before the right press the text is under the pointer"
    );

    mouse("mousedown", at.0, at.1, 2);

    let hit = under(at.0, at.1);
    assert!(
        is_capture(&hit),
        "the browser's hit test at the press point must find the capture textarea, found <{}>",
        hit.tag_name()
    );
    let r = f.capture().get_bounding_client_rect();
    assert!(
        r.x() <= at.0 as f64
            && at.0 as f64 <= r.x() + r.width()
            && r.y() <= at.1 as f64
            && at.1 as f64 <= r.y() + r.height(),
        "the textarea's box must contain the press point"
    );
    assert!(
        document().active_element().as_deref() == Some(f.capture().as_ref()),
        "the parked textarea still holds focus — the menu's items fire on the focused editable"
    );
    f.teardown();
}

/// Once the browser has dispatched `contextmenu` at the parked textarea its
/// hit test is done, and the textarea goes back off-screen so the next left
/// press finds the editor's text again. Kills: never scheduling the unpark.
#[page_test]
async fn the_textarea_goes_back_off_screen_after_the_contextmenu_dispatch() {
    let f = Fixture::mount();
    let at = f.point(1, 4);
    f.focus_at(at);
    let (ev, tag) = f.right_press(at);
    assert_eq!(
        tag, "TEXTAREA",
        "the contextmenu dispatch targets the parked textarea"
    );
    assert!(
        !ev.default_prevented(),
        "with the flag off nothing rinch does may suppress the browser's editing menu"
    );

    sleep(150).await;

    let hit = under(at.0, at.1);
    assert!(
        !is_capture(&hit),
        "after the dispatch the press point must resolve to the editor again, found <{}>",
        hit.tag_name()
    );
    let r = f.capture().get_bounding_client_rect();
    assert!(
        r.width() <= 1.0 && r.height() <= 1.0 && r.x() < 0.5 && r.y() < 0.5,
        "the textarea is back in its off-screen 1px box, got {}x{} at ({}, {})",
        r.width(),
        r.height(),
        r.x(),
        r.y()
    );
    f.teardown();
}

/// On Linux and macOS the menu opens at the press, and the release usually
/// goes to the menu window rather than the page — so with the `contextmenu`
/// dispatched and no `mouseup` ever seen, the textarea must still go back.
/// Kills: a park that lasts until the right-button release.
#[page_test]
async fn a_held_right_press_still_unparks_after_the_contextmenu_dispatch() {
    let f = Fixture::mount();
    let at = f.point(0, 5);
    f.focus_at(at);
    mouse("mousedown", at.0, at.1, 2);
    let target = under(at.0, at.1);
    assert!(is_capture(&target), "precondition: parked at the press");
    mouse_on(&target, "contextmenu", at.0, at.1, 2);
    // No mouseup: the menu has the pointer.

    sleep(150).await;

    let hit = under(at.0, at.1);
    assert!(
        !is_capture(&hit),
        "the contextmenu dispatch alone unparks the textarea, found <{}>",
        hit.tag_name()
    );
    f.teardown();
}

/// A left press that lands on the still-parked textarea (a fast second click
/// inside the unpark window) is the editor's click: it places the caret where
/// the pointer is rather than blurring the editor for "another text field".
/// Kills: treating a press on the capture textarea like a press on any textarea.
#[page_test]
fn a_left_press_on_the_parked_textarea_still_places_the_caret() {
    let f = Fixture::mount();
    let first = f.point(0, 2);
    f.focus_at(first);
    mouse("mousedown", first.0, first.1, 2);
    assert!(is_capture(&under(first.0, first.1)), "parked");

    // The textarea is 30px square around the press; a point inside that box
    // but on a different character.
    let second = f.point(0, 3);
    let hit = under(second.0, second.1);
    assert!(
        is_capture(&hit),
        "precondition: the second press lands on the parked textarea"
    );
    mouse_on(&hit, "mousedown", second.0, second.1, 0);

    assert!(
        document().active_element().as_deref() == Some(f.capture().as_ref()),
        "the editor keeps focus"
    );
    let sel = f.handle.selection();
    assert!(
        sel.is_empty(),
        "a plain left press places a caret, got {sel:?}"
    );
    // The centre of character 3 resolves to the boundary either side of it.
    assert!(
        (4..=5).contains(&sel.head().0),
        "the caret lands at the second press's character, got {sel:?}"
    );
    assert!(
        !is_capture(&under(second.0, second.1)),
        "and the textarea is unparked"
    );
    f.teardown();
}

/// However a press ends — even when no menu ever answers it (a key an app
/// cancelled, a platform whose keys open none, a release that never arrives) —
/// the parked textarea goes back 100 ms after the press or key that parked it,
/// and a click on page content under its box after that reaches the content.
/// Inside those 100 ms a click in the 30 px box does go to the textarea (the
/// reviewer measured a click at +30 and +80 ms lost, one at +150 ms delivered).
/// Kills: a park that waits for a `contextmenu`, a release or a timeout of
/// seconds before it goes back.
#[page_test]
async fn a_park_no_menu_answers_lets_clicks_reach_page_content_after_100_ms() {
    let f = Fixture::mount();
    f.focus_at(f.point(0, 1));
    f.handle.set_selection(Selection::cursor(Pos(21)));
    let (_, cy) = f.point(1, 3);
    let cx = caret_x(&f.paragraph(1), 3);
    // Page content where the menu key's box will sit: a button over the text.
    let button = document().create_element("button").unwrap();
    button.set_attribute(HOST_MARKER, "").unwrap();
    button
        .set_attribute(
            "style",
            &format!(
                "position: fixed; left: {}px; top: {}px; width: 20px; height: 10px; \
                 margin: 0; padding: 0; border: 0; z-index: 10;",
                cx + 2.0,
                cy - 5.0
            ),
        )
        .unwrap();
    document().body().unwrap().append_child(&button).unwrap();
    let probe = (cx + 12.0, cy);
    assert!(
        under(probe.0, probe.1).is_same_node(Some(&button)),
        "positive control: the button is what a click at the probe point reaches"
    );

    // The menu key, with no `contextmenu` after it.
    key_event(&f.capture(), "keydown", "ContextMenu", false);
    assert!(
        is_capture(&under(probe.0, probe.1)),
        "precondition: the key parks the textarea over the button"
    );
    sleep(250).await;
    let hit = under(probe.0, probe.1);
    assert!(
        hit.is_same_node(Some(&button)),
        "a moment later a click there reaches the button again, found <{}>",
        hit.tag_name()
    );

    // A right press no menu and no release follow.
    let at = f.point(0, 8);
    mouse("mousedown", at.0, at.1, 2);
    assert!(
        is_capture(&under(at.0, at.1)),
        "precondition: the press parks the textarea"
    );
    sleep(250).await;
    let hit = under(at.0, at.1);
    assert!(
        !is_capture(&hit),
        "a moment later the press point is the editor's again, found <{}>",
        hit.tag_name()
    );
    button.remove();
    f.teardown();
}

/// Where the browser fires `contextmenu` at the **release** — Windows, for the
/// right button and for the menu key (by reading Chromium; not measured here) —
/// a press held longer than the park must still give the editing menu: the
/// release parks the textarea again when no `contextmenu` has come for the press
/// yet, and only then. Kills: no re-park at a right-button release; none at the
/// menu key's; a release re-parking after the menu already came.
#[page_test]
async fn a_menu_that_follows_the_release_still_finds_the_textarea() {
    let f = Fixture::mount();
    let at = f.point(0, 8);
    f.focus_at(at);

    // Where the menu came at the press, a release somewhere else parks nothing.
    mouse("mousedown", at.0, at.1, 2);
    let target = under(at.0, at.1);
    assert!(is_capture(&target), "precondition: parked at the press");
    mouse_on(&target, "contextmenu", at.0, at.1, 2);
    let away = f.point(1, 10);
    mouse("mouseup", away.0, away.1, 2);
    assert!(
        !is_capture(&under(away.0, away.1)),
        "a release after the menu came does not park the textarea again"
    );
    sleep(250).await;

    mouse("mousedown", at.0, at.1, 2);
    sleep(250).await;
    assert!(
        !is_capture(&under(at.0, at.1)),
        "a held press leaves nothing parked"
    );
    // Released a little way from where it went down.
    let up = (at.0 + 3.0, at.1);
    mouse("mouseup", up.0, up.1, 2);
    let target = under(up.0, up.1);
    assert!(
        is_capture(&target),
        "the release parks the textarea again, found <{}>",
        target.tag_name()
    );
    let ev = mouse_on(&target, "contextmenu", up.0, up.1, 2);
    assert!(!ev.default_prevented());
    sleep(150).await;
    assert!(
        !is_capture(&under(up.0, up.1)),
        "and it goes back after the menu"
    );

    // The menu key, whose `contextmenu` follows its release.
    f.handle.set_selection(Selection::cursor(Pos(21)));
    let (_, cy) = f.point(1, 3);
    let probe = (caret_x(&f.paragraph(1), 3) + 6.0, cy);
    let ta = f.capture();
    key_event(&ta, "keydown", "ContextMenu", false);
    sleep(250).await;
    assert!(
        !is_capture(&under(probe.0, probe.1)),
        "a held key leaves nothing parked"
    );
    key_event(&ta, "keyup", "ContextMenu", false);
    let target = under(probe.0, probe.1);
    assert!(
        is_capture(&target),
        "the key's release parks the textarea at the caret again, found <{}>",
        target.tag_name()
    );
    mouse_on(&target, "contextmenu", probe.0, probe.1, 0);
    sleep(150).await;
    assert!(!is_capture(&under(probe.0, probe.1)));
    f.teardown();
}

/// A release parks again only over the cycle's own editor: a right press
/// dragged out onto page content and released there — where Windows would open
/// its menu (by reading Chromium) — belongs to that content, not to the editor.
/// Kills: a release re-parking wherever it lands.
#[page_test]
async fn a_release_over_page_content_does_not_park_the_textarea() {
    let f = Fixture::mount();
    let at = f.point(0, 8);
    f.focus_at(at);
    let host = f.host.get_bounding_client_rect();
    let button = document().create_element("button").unwrap();
    button.set_attribute(HOST_MARKER, "").unwrap();
    button
        .set_attribute(
            "style",
            &format!(
                "position: fixed; left: {}px; top: {}px; width: 60px; height: 30px; \
                 margin: 0; padding: 0; border: 0; z-index: 10;",
                host.x() + 20.0,
                host.y() + host.height() + 40.0
            ),
        )
        .unwrap();
    document().body().unwrap().append_child(&button).unwrap();
    let out = centre(&button);

    mouse("mousedown", at.0, at.1, 2);
    sleep(250).await;
    assert!(
        under(out.0, out.1).is_same_node(Some(&button)),
        "positive control: the release point is the button"
    );
    mouse("mouseup", out.0, out.1, 2);

    let hit = under(out.0, out.1);
    assert!(
        hit.is_same_node(Some(&button)),
        "a release over page content parks nothing there, found <{}>",
        hit.tag_name()
    );
    button.remove();
    f.teardown();
}

/// Focus moving to another element ends the menu cycle there and then — the
/// field gives up the sentinel — rather than on a timer. Kills: nothing ending a
/// cycle when focus leaves the textarea.
#[page_test]
fn focus_moving_elsewhere_ends_the_menu_cycle() {
    let f = Fixture::mount();
    let at = f.point(0, 3);
    f.focus_at(at);
    f.right_press(at);
    let ta = f.capture();
    assert!(
        ta.value().starts_with(SENTINEL),
        "precondition: the cycle holds the field"
    );
    let other: web_sys::HtmlInputElement = document()
        .create_element("input")
        .unwrap()
        .dyn_into()
        .unwrap();
    other.set_attribute(HOST_MARKER, "").unwrap();
    document().body().unwrap().append_child(&other).unwrap();

    other.focus().unwrap();

    assert!(
        !ta.value().starts_with(SENTINEL),
        "the cycle ended with focus leaving, got {:?}",
        ta.value()
    );
    other.remove();
    f.teardown();
}
