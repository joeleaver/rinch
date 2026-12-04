//! A moved row holding an open select, an editor, a modal, an iframe.

use super::*;

/// An open `Select` in a row a keyed reorder moves: its trigger holds the
/// focus and its list's key entry is live. With `moveBefore` the list stays
/// open and still takes the keyboard; without it the focus leaves the trigger
/// and the list closes (the #1478 behaviour).
#[page_test]
fn an_open_select_in_a_moved_row_stays_open_and_keeps_its_keys() {
    let host = host();
    let rows = Signal::new(vec![1u32, 2, 3]);
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let list = s.create_element("div");
        list.set_attribute("id", "sel-list");
        for_each_dom_typed(
            s,
            &list,
            move || rows.get(),
            |n: &u32| n.to_string(),
            move |n: u32, s: &mut RenderScope| {
                let row = s.create_element("section");
                row.set_attribute("data-row", &n.to_string());
                let sel = Select {
                    value: "a".into(),
                    data: vec![
                        SelectOption::new("a", "A"),
                        SelectOption::new("b", "B"),
                        SelectOption::new("c", "C"),
                    ],
                    ..Default::default()
                }
                .render(s, &[]);
                row.append_child(&sel);
                row
            },
        );
        list
    });
    assert_eq!(order("sel-list"), "1,2,3", "positive control: rendered");
    // Row 3 is moved to the front by the reversal.
    let trigger: web_sys::HtmlElement = by_id("sel-list")
        .query_selector("[data-row='3'] .rinch-select__input")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();
    trigger.focus().unwrap();
    keydown(&trigger, "Enter");
    assert_eq!(
        trigger.get_attribute("aria-expanded").as_deref(),
        Some("true"),
        "positive control: the key reached rinch and opened the list"
    );
    let highlighted = || trigger.get_attribute("aria-activedescendant");
    keydown(&trigger, "ArrowDown");
    let before = highlighted();
    assert!(before.is_some(), "positive control: a row is highlighted");

    let moved_before = trigger.parent_element().map(|_| order("sel-list"));
    rows.set(vec![3, 1, 2]);
    assert_eq!(order("sel-list"), "3,1,2", "positive control: reordered");
    assert_ne!(moved_before.as_deref(), Some("3,1,2"));
    assert!(trigger.is_connected());

    let on_trigger = document()
        .active_element()
        .is_some_and(|el| el.is_same_node(Some(trigger.unchecked_ref())));
    if has_move_before() {
        assert!(on_trigger, "the trigger kept the focus");
        assert_eq!(
            trigger.get_attribute("aria-expanded").as_deref(),
            Some("true"),
            "so the list stayed open"
        );
        keydown(&trigger, "ArrowDown");
        assert_ne!(
            highlighted(),
            before,
            "and its key entry still takes the keyboard"
        );
        // Escape goes to the dismiss stack's entry for the list.
        keydown(&trigger, "Escape");
        assert_eq!(
            trigger.get_attribute("aria-expanded").as_deref(),
            Some("false"),
            "Escape still closes it"
        );
    } else {
        assert!(!on_trigger, "no moveBefore: the focus left the trigger");
        assert_eq!(
            trigger.get_attribute("aria-expanded").as_deref(),
            Some("false"),
            "and the list closed"
        );
    }
    root.unmount();
    host.remove();
}

/// An editor in a row a keyed reorder moves keeps the keyboard. Its capture
/// `<textarea>` is on `<body>`, outside the row, so this held before the fix
/// too (a control: it must not regress).
#[page_test]
fn an_editor_in_a_moved_row_keeps_the_keyboard() {
    let host = host();
    let rows = Signal::new(vec![1u32, 2, 3]);
    let handles: Rc<RefCell<Vec<rinch_web::EditorHandle>>> = Default::default();
    let hs = handles.clone();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let list = s.create_element("div");
        list.set_attribute("id", "ed-list");
        let hs = hs.clone();
        for_each_dom_typed(
            s,
            &list,
            move || rows.get(),
            |n: &u32| n.to_string(),
            move |n: u32, s: &mut RenderScope| {
                let row = s.create_element("section");
                row.set_attribute("data-row", &n.to_string());
                let h = rinch_web::create_editor();
                hs.borrow_mut().push(h.clone());
                let ed = rinch_web::Editor {
                    editor: Some(h),
                    content: format!("<p>row {n}</p>"),
                    ..Default::default()
                };
                let node = ed.render(s, &[]);
                row.append_child(&node);
                row
            },
        );
        list
    });
    assert_eq!(order("ed-list"), "1,2,3", "positive control: rendered");
    for k in 0..3usize {
        rows.set(vec![1, 2, 3]);
        assert_eq!(order("ed-list"), "1,2,3", "positive control: reset");
        let h = handles.borrow()[k].clone();
        h.focus();
        assert_eq!(active(), "TEXTAREA", "positive control: editor focused");
        let events = FocusEvents::watch();
        rows.set(vec![3, 2, 1]);
        assert_eq!(order("ed-list"), "3,2,1", "positive control: reversed");
        assert_eq!(
            active(),
            "TEXTAREA",
            "editor {k}: the capture field kept the focus"
        );
        assert_eq!(events.count(), 0, "editor {k}: no focus event");
        assert!(h.insert_text("Z"), "editor {k}: and typing still lands");
        let typed = by_id("ed-list").text_content().unwrap_or_default();
        assert_eq!(
            typed.matches('Z').count(),
            k + 1,
            "editor {k}: in its document"
        );
    }
    root.unmount();
    host.remove();
}

/// A `Modal` that lives in a row: opened from a button in another row, it
/// takes the focus inside (#695). Reordering the rows while it is open moves
/// the modal's row (focus inside it) and the opener's row; closing then hands
/// the focus back to the opener.
#[page_test]
fn an_open_modal_in_a_moved_row_keeps_focus_and_restores_it_on_close() {
    let host = host();
    let rows = Signal::new(vec![1u32, 2, 3]);
    let open = Signal::new(false);
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let list = s.create_element("div");
        list.set_attribute("id", "mo-list");
        for_each_dom_typed(
            s,
            &list,
            move || rows.get(),
            |n: &u32| n.to_string(),
            move |n: u32, s: &mut RenderScope| {
                let row = s.create_element("section");
                row.set_attribute("data-row", &n.to_string());
                let b = s.create_element("button");
                b.set_attribute("id", &format!("mo-btn-{n}"));
                b.set_attribute("style", "display: block; width: 120px; height: 28px");
                row.append_child(&b);
                if n == 3 {
                    let inside = s.create_element("input");
                    inside.set_attribute("id", "mo-inside");
                    let modal = Modal {
                        opened_fn: Some(Rc::new(move || open.get())),
                        trap_focus: true,
                        with_close_button: false,
                        ..Default::default()
                    }
                    .render(s, &[inside]);
                    row.append_child(&modal);
                }
                row
            },
        );
        list
    });
    assert_eq!(order("mo-list"), "1,2,3", "positive control: rendered");
    by_id("mo-btn-2").focus().unwrap();
    assert_eq!(
        active(),
        "mo-btn-2",
        "positive control: the opener is focused"
    );
    open.set(true);
    assert_eq!(
        active(),
        "mo-inside",
        "positive control: the modal took the focus"
    );

    // [1,2,3] -> [3,2,1]: the reconcile keeps one row and moves two, so the
    // modal's row or the opener's (or both) move; do it both ways round.
    for target in [vec![3u32, 2, 1], vec![2, 3, 1], vec![1, 2, 3]] {
        if active() != "mo-inside" {
            by_id("mo-inside").focus().unwrap();
        }
        let want = target
            .iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        rows.set(target);
        assert_eq!(order("mo-list"), want, "positive control: reordered");
        if has_move_before() {
            assert_eq!(active(), "mo-inside", "{want}: focus stayed in the modal");
        }
    }
    by_id("mo-inside").focus().unwrap();
    open.set(false);
    assert_eq!(
        active(),
        "mo-btn-2",
        "closing gives the focus back to the opener, wherever its row is now"
    );
    root.unmount();
    host.remove();
}

/// What else the state-preserving move keeps: a same-origin `<iframe>`'s
/// window (`insertBefore` unloads it and loads a new one) and a scroller's
/// offset.
///
/// Measured in Chrome 153, plain page: after `insertBefore` of the row the
/// frame's window is a new one (a mark on the old window is gone) and
/// `scrollTop` is 0; after `moveBefore` the mark is still there and
/// `scrollTop` is unchanged. Firefox 157 (CI) keeps the frame's window and
/// resets `scrollTop` to 0, so the offset is asserted outside Gecko only and
/// Gecko's is left unpinned (it is the browser's to change).
#[page_test]
fn a_moved_row_keeps_its_iframe_and_its_scroll_offset() {
    let host = host();
    type Slots = (NodeHandle, NodeHandle, NodeHandle);
    let slots: Rc<RefCell<Option<Slots>>> = Default::default();
    let sl = slots.clone();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let page = s.create_element("div");
        let row = s.create_element("div");
        let frame = s.create_element("iframe");
        frame.set_attribute("id", "st-frame");
        row.append_child(&frame);
        let scroller = s.create_element("div");
        scroller.set_attribute("id", "st-scroll");
        scroller.set_attribute("style", "height: 40px; overflow: auto");
        let tall = s.create_element("div");
        tall.set_attribute("style", "height: 400px");
        scroller.append_child(&tall);
        row.append_child(&scroller);
        page.append_child(&row);
        let other = s.create_element("p");
        page.append_child(&other);
        *sl.borrow_mut() = Some((page.clone(), row, other));
        page
    });
    let (_page, row, other) = slots.borrow_mut().take().unwrap();
    let mark = || {
        js_sys::eval("document.getElementById('st-frame').contentWindow.__mark === 7")
            .unwrap()
            .as_bool()
            .unwrap()
    };
    js_sys::eval("document.getElementById('st-frame').contentWindow.__mark = 7").unwrap();
    by_id("st-scroll").set_scroll_top(120);
    assert!(mark(), "positive control: the frame's window is marked");
    assert_eq!(by_id("st-scroll").scroll_top(), 120, "positive control");

    other.insert_after(&row);
    assert_eq!(
        by_id("st-frame")
            .parent_element()
            .unwrap()
            .previous_element_sibling()
            .map(|el| el.tag_name()),
        Some("P".to_string()),
        "positive control: the row is after the paragraph"
    );
    if has_move_before() {
        assert!(mark(), "the iframe was not reloaded");
        if !engine::is_gecko() {
            assert_eq!(
                by_id("st-scroll").scroll_top(),
                120,
                "the scroll offset held"
            );
        }
    } else {
        assert!(!mark(), "no moveBefore: the iframe's window is a new one");
    }
    root.unmount();
    host.remove();
}
