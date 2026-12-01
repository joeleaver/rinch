//! Which menu a right press opens, by what it lands on.

use super::*;

// ── The right-press caret rule ──────────────────────────────────────────────

/// A right press inside the selection keeps it (that is what the menu's Cut and
/// Copy act on); outside it moves the caret to the press point. Kills: a
/// right press that always places a caret (what `main` did) or never does.
#[page_test]
fn a_right_press_keeps_a_selection_it_lands_in_and_moves_the_caret_otherwise() {
    let f = Fixture::mount();
    f.focus_at(f.point(0, 1));
    f.handle
        .set_selection(Selection::text(Pos(WORLD.0), Pos(WORLD.1)));
    assert_eq!(
        f.handle.selection_clipboard().map(|(_, t)| t).as_deref(),
        Some("world"),
        "positive control: the selection is the word"
    );

    let inside = f.point(0, 8); // the 'r' of "world"
    f.right_press(inside);
    assert_eq!(
        f.handle.selection(),
        Selection::text(Pos(WORLD.0), Pos(WORLD.1)),
        "a right press inside the selection keeps it"
    );

    let outside = f.point(1, 3); // inside "Second"
    f.right_press(outside);
    let sel = f.handle.selection();
    assert!(
        sel.is_empty(),
        "a right press outside the selection collapses it, got {sel:?}"
    );
    assert!(
        (21..=22).contains(&sel.head().0),
        "and moves the caret to the press point (either side of character 3), got {sel:?}"
    );
    f.teardown();
}

/// On macOS a Control-click is the context click: a *left* press carrying
/// `ctrlKey`, which the browser answers with `contextmenu`. It gets the same
/// caret rule and park as a right press there, and only there — elsewhere a
/// Control-click is a click. `navigator.platform` stands in for a Mac here; the
/// real thing is unverified. Kills: a Control-click never parking; one parking
/// on every platform.
#[page_test]
fn on_macos_a_control_click_opens_the_editing_menu_too() {
    let f = Fixture::mount();
    f.focus_at(f.point(1, 2));
    let at = f.point(0, 8);

    fake_platform(Some("MacIntel"));
    mouse_with_ctrl(&under(at.0, at.1), "mousedown", at.0, at.1, 0, true);
    let parked = under(at.0, at.1);
    let head = f.handle.selection();
    fake_platform(None);

    assert!(
        is_capture(&parked),
        "a Mac Control-click parks the textarea, found <{}>",
        parked.tag_name()
    );
    assert!(
        head.is_empty() && (9..=10).contains(&head.head().0),
        "with the right-press caret rule: the caret moves to the press, got {head:?}"
    );
    mouse_on(&parked, "contextmenu", at.0, at.1, 0);
    keydown(&f.capture(), "Escape");

    // Off the Mac it is a click: the caret moves and nothing is parked.
    let at = f.point(1, 5);
    mouse_with_ctrl(&under(at.0, at.1), "mousedown", at.0, at.1, 0, true);
    let hit = under(at.0, at.1);
    mouse_with_ctrl(&hit, "mouseup", at.0, at.1, 0, true);
    assert!(
        !is_capture(&hit),
        "a Control-click on Linux is a click, found <{}>",
        hit.tag_name()
    );
    assert!(
        !f.capture().value().starts_with(SENTINEL),
        "and starts no menu cycle"
    );
    f.teardown();
}

/// A right press on a horizontal rule node-selects it before parking — the rule
/// has no text for a caret — so the menu's Copy and Cut act on the rule: the
/// field carries a selection. Kills: a right press on a leaf that does not
/// node-select it.
#[page_test]
fn a_right_press_on_a_horizontal_rule_selects_it_for_the_menu() {
    let f = Fixture::mount_content(RULE, false);
    f.focus_at(f.point(0, 2));
    let hr = rule();
    let at = centre(&hr);
    assert!(
        under(at.0, at.1).is_same_node(Some(&hr)),
        "positive control: the press lands on the rule"
    );

    let (_, tag) = f.right_press(at);

    assert_eq!(tag, "TEXTAREA");
    let sel = f.handle.selection();
    assert_eq!(
        (sel.from(), sel.to()),
        (Pos(RULE_AT), Pos(RULE_AT + 1)),
        "the rule is node-selected, got {sel:?}"
    );
    let (start, end) = selection_span(&f.capture());
    assert!(
        end > start,
        "and the field has a selection for Copy / Cut, got {start}..{end}"
    );
    f.teardown();
}

// ── Links and images ────────────────────────────────────────────────────────

/// A right press on a link with nothing selected there keeps the browser's own
/// link menu (Open link, Copy link address): nothing is parked and the
/// `contextmenu` goes to the `<a>`. The caret moves to the press point first, as
/// a native `contenteditable` moves it (measured in Chrome 153). A selection
/// somewhere else changes nothing. Kills: parking over a link regardless.
#[page_test]
fn a_right_press_on_a_link_with_nothing_selected_there_keeps_the_link_menu() {
    let f = Fixture::mount_content(LINK_IMAGE, false);
    f.focus_at(f.point(0, 2));
    let on_link = f.point(0, 8); // the 'n' of "link"

    for elsewhere in [Selection::cursor(Pos(3)), Selection::text(Pos(17), Pos(20))] {
        f.handle.set_selection(elsewhere.clone());
        let (ev, tag) = f.right_press(on_link);
        assert_eq!(
            tag, "A",
            "{elsewhere:?}: the contextmenu targets the link, not a parked textarea"
        );
        assert!(
            !ev.default_prevented(),
            "{elsewhere:?}: nothing suppresses the browser's link menu"
        );
        let sel = f.handle.selection();
        assert!(
            sel.is_empty() && (LINK.0..=LINK.1).contains(&sel.head().0),
            "{elsewhere:?}: the caret moves onto the link, as in a native editor, got {sel:?}"
        );
        assert!(
            !f.capture().value().starts_with(SENTINEL),
            "{elsewhere:?}: and no menu cycle took the field"
        );
    }

    // A link is not an editing context, so the page-wide suppression flag takes
    // its menu away here as it does on any other link (issue #812).
    rinch_web::set_suppress_native_context_menu(true);
    f.handle.set_selection(Selection::cursor(Pos(3)));
    let (ev, tag) = f.right_press(on_link);
    assert_eq!(tag, "A", "with the flag on nothing is parked either");
    assert!(
        ev.default_prevented(),
        "and the flag suppresses the link menu"
    );
    f.teardown();
}

/// A right press on an image with nothing selected there keeps the browser's
/// image menu (Save image, Copy image): nothing is parked, the `contextmenu`
/// goes to the `<img>`, and the selection stays where it was — a native
/// `contenteditable` does not select the image either (measured). Kills:
/// parking over an image regardless.
#[page_test]
async fn a_right_press_on_an_image_with_nothing_selected_there_keeps_the_image_menu() {
    let f = Fixture::mount_content(LINK_IMAGE, false);
    f.focus_at(f.point(0, 2));
    let at = centre(&loaded_image().await);

    for elsewhere in [Selection::cursor(Pos(3)), Selection::text(Pos(17), Pos(20))] {
        f.handle.set_selection(elsewhere.clone());
        let (ev, tag) = f.right_press(at);
        assert_eq!(
            tag, "IMG",
            "{elsewhere:?}: the contextmenu targets the image, not a parked textarea"
        );
        assert!(!ev.default_prevented());
        assert_eq!(
            f.handle.selection(),
            elsewhere,
            "the selection is left where it was"
        );
    }
    f.teardown();
}

/// A right press inside a non-empty selection parks as it does anywhere else,
/// even over a link or an image, so the menu's Cut / Copy / Paste act on that
/// selection — kept whole, not collapsed onto the link or narrowed to the
/// image. An image that is itself the selection counts too. Kills: never parking
/// over a link or an image; node-selecting an image the selection already holds.
#[page_test]
async fn a_right_press_inside_a_selection_parks_over_a_link_or_an_image() {
    let f = Fixture::mount_content(LINK_IMAGE, false);
    f.focus_at(f.point(0, 2));
    let image = centre(&loaded_image().await);
    // From "llo" in paragraph 1, over the link and the image, to " e" after it.
    let spanning = Selection::text(Pos(3), Pos(30));

    f.handle.set_selection(spanning.clone());
    let (_, tag) = f.right_press(f.point(0, 8));
    assert_eq!(tag, "TEXTAREA", "parked over the link inside the selection");
    assert_eq!(f.handle.selection(), spanning, "the selection is kept");

    keydown(&f.capture(), "Escape");
    let (_, tag) = f.right_press(image);
    assert_eq!(
        tag, "TEXTAREA",
        "parked over the image inside the selection"
    );
    assert_eq!(
        f.handle.selection(),
        spanning,
        "the image is not node-selected out of the selection"
    );

    keydown(&f.capture(), "Escape");
    let image_only = Selection::node_at(&f.handle.doc(), Pos(IMAGE_AT)).expect("the image node");
    f.handle.set_selection(image_only.clone());
    let (_, tag) = f.right_press(image);
    assert_eq!(tag, "TEXTAREA", "parked over the selected image");
    assert_eq!(f.handle.selection(), image_only);
    let (start, end) = selection_span(&f.capture());
    assert!(end > start, "and the field has a selection for Copy / Cut");
    f.teardown();
}

/// An app's `data-oncontextmenu` wins over links and images as it does over the
/// rest of the editor: it is dispatched and suppresses the browser's menu, and
/// nothing is parked — outside the selection and inside it. Kills: parking over
/// a link inside a selection without asking the app.
#[page_test]
async fn an_apps_context_menu_handler_wins_over_links_and_images_too() {
    let f = Fixture::mount_content(LINK_IMAGE, true);
    f.focus_at(f.point(0, 2));
    let image = centre(&loaded_image().await);
    let link = f.point(0, 8);
    let cases = [
        (
            "a link, caret elsewhere",
            Selection::cursor(Pos(3)),
            link,
            "A",
        ),
        (
            "an image, caret elsewhere",
            Selection::cursor(Pos(3)),
            image,
            "IMG",
        ),
        (
            "a link inside a selection",
            Selection::text(Pos(3), Pos(30)),
            link,
            "A",
        ),
    ];
    for (i, (label, selection, at, want)) in cases.into_iter().enumerate() {
        f.handle.set_selection(selection);
        let (ev, tag) = f.right_press(at);
        assert_eq!(tag, want, "{label}: nothing parked");
        assert!(
            ev.default_prevented(),
            "{label}: the app's handler suppresses the browser's menu"
        );
        assert_eq!(f.app_menu.get(), i as u32 + 1, "{label}: and is dispatched");
    }
    f.teardown();
}
