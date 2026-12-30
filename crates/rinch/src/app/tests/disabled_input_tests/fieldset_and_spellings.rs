//! `<fieldset disabled>`, the boolean-attribute rule, programmatic focus and
//! the `"false"` spellings.

use super::*;

// ── 5. <fieldset disabled> ──────────────────────────────────────────────────

/// A disabled `<fieldset>` is the one element whose `disabled` reaches its
/// descendants — that is what the element is for.
#[test]
fn a_disabled_fieldset_disables_its_subtree() {
    let (mut app, ids, _log) = mount_fixture();
    let order = app.collect_focusable_nodes();

    assert!(
        !order.contains(&ids.in_fieldset),
        "a control nested below a disabled fieldset is not a Tab stop: {order:?}"
    );

    click_center(&mut app, ids.in_fieldset);
    assert_eq!(
        app.focused_input_node_id, None,
        "and takes no claim from a press"
    );
}

/// HTML's carve-out: controls inside the fieldset's first `<legend>` stay
/// enabled, so a form can put the "enable this section" control there.
#[test]
fn the_first_legend_escapes_a_disabled_fieldset() {
    let (mut app, ids, _log) = mount_fixture();
    let order = app.collect_focusable_nodes();

    assert!(
        order.contains(&ids.in_legend),
        "the legend's control stays reachable: {order:?}"
    );

    click_center(&mut app, ids.in_legend);
    assert_eq!(app.focused_input_node_id, Some(ids.in_legend));
    type_str(&mut app, "ok");
    assert_eq!(focused_text(&app), "ok", "and stays editable");
}

// ── 6. the boolean-attribute rule ───────────────────────────────────────────

/// Presence is the whole value of the HTML attribute — `"false"` included, the
/// way a browser reads it (issue #612).
///
/// Measured rather than recalled, and measured outside rinch: Chrome 150 answers
/// `.disabled === true` and `el.matches(":disabled") === true` for
/// `<button disabled="false">`, and `.readOnly === true` for
/// `<input readonly="false">`. Desktop used to answer the opposite for the same
/// markup while `rinch-web` handed the attribute straight to the browser, so the
/// escape was a pure divergence.
#[test]
fn the_html_attribute_is_presence_only_whatever_its_value() {
    let (mut app, ids, _log) = mount_fixture();

    // `disabled="false"` takes no claim, exactly like `disabled=""`.
    click_center(&mut app, ids.disabled_false);
    assert_eq!(
        app.focused_input_node_id, None,
        "`disabled=\"false\"` is disabled, so the press claims nothing"
    );
    assert_eq!(app.focus_target, FocusTarget::None);

    // Removing the attribute is how markup says *enabled* — and the only way.
    set_attr(&mut app, ids.disabled_false, "disabled", None);
    click_center(&mut app, ids.disabled_false);
    assert_eq!(app.focused_input_node_id, Some(ids.disabled_false));
    type_str(&mut app, "ok");
    assert_eq!(focused_text(&app), "ok");

    // `readonly="false"` is read-only the same way: it focuses, and refuses text.
    click_center(&mut app, ids.readonly_false);
    assert_eq!(app.focused_input_node_id, Some(ids.readonly_false));
    type_str(&mut app, "z");
    assert_eq!(
        focused_text(&app),
        "",
        "`readonly=\"false\"` is read-only (#612)"
    );
}

/// The other half of #612: rinch's **own** `data-disabled` keeps the `"false"`
/// escape, so the change is a split of one rule into two rather than a removal.
///
/// `rinch-web` implements the sibling escape for `data-nofocus` deliberately
/// (`[data-nofocus]:not([data-nofocus="false" i])`), which is what makes this a
/// two-backend convention rather than the desktop quirk the HTML pair's escape
/// was. Its web twin is `rinch-web/tests/it/focus/nofocus.rs::the_false_value_opts_out`.
#[test]
fn the_data_escape_survives_on_rinchs_own_attribute() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.data_disabled_false);
    assert_eq!(app.focused_input_node_id, Some(ids.data_disabled_false));
    type_str(&mut app, "ok");
    assert_eq!(focused_text(&app), "ok");

    // Any other value disables, whatever it says — presence is still the rule,
    // `"false"` is merely the one string excused from it. The claim is released
    // when that happens, so the surviving text is read from the DOM rather than
    // from `focused_input_state` (which is gone by then, not empty).
    set_attr(
        &mut app,
        ids.data_disabled_false,
        "data-disabled",
        Some("no"),
    );
    type_str(&mut app, "z");
    assert_eq!(
        dom_value(&app, ids.data_disabled_false),
        "ok",
        "a disabled field accepts no edit"
    );
    assert_eq!(
        app.focused_input_node_id, None,
        "and it releases the keyboard, like any field that goes disabled"
    );
}

// ── 6. the route neither the collector nor the claim can guard ──────────────

/// Programmatic focus — `request_focus`, or a click handler calling
/// `node.focus()` — is the one way into a disabled field that neither the Tab
/// collector nor the mousedown claim stands in front of: both filter *before*
/// `try_focus_input` is reached, so its own refusal is the only thing there.
///
/// Found by mutation during review: deleting that refusal left the entire
/// workspace suite green. It was correct and load-bearing, and completely
/// unverified.
#[test]
fn programmatic_focus_refuses_a_disabled_field() {
    let (mut app, ids, _log) = mount_fixture();

    app.try_focus_input(ids.disabled);

    assert_eq!(
        app.focus_target,
        FocusTarget::None,
        "a disabled field takes no claim from `request_focus` either"
    );
    assert!(
        app.focused_input_state.is_none(),
        "and no EditableState is installed over it"
    );
}

/// The same for a field disabled by an enclosing `<fieldset>` rather than by
/// its own attribute — the refusal asks `node_is_disabled_in_tree`, so it must
/// hold for the inherited case too.
#[test]
fn programmatic_focus_refuses_a_field_inside_a_disabled_fieldset() {
    let (mut app, ids, _log) = mount_fixture();

    app.try_focus_input(ids.in_fieldset);

    assert_eq!(app.focus_target, FocusTarget::None);
    assert!(app.focused_input_state.is_none());
}

// ── 7. the guarantee a merge nearly deleted ────────────────────────────────

/// A **form control** inside a `<fieldset disabled>` takes no claim from a
/// pointer press either, and a plain focusable there does (#3771).
///
/// This pins `resolve_click_focus`'s use of `node_is_disabled_in_tree` rather
/// than `node_is_disabled`, and it exists because that call was one merge away
/// from being deleted with nothing failing.
///
/// #316 item 3 collapsed the mousedown claim's inline walk and `handle_click`'s
/// release check into the single `resolve_click_focus`. This branch's inline
/// walk asked the **fieldset-aware** question; the collapsed function on `main`
/// asked the self-only one. Resolving that conflict by taking `main`'s version
/// verbatim — the obvious, ordinary-looking resolution — compiles, passes every
/// other test, and silently removes this guarantee, because the only tests that
/// would notice live on the branch whose behaviour was discarded.
///
/// A `<fieldset disabled>` is the only shape that separates the two predicates:
/// every other disabled control fails both. The fieldset reaches only its form
/// controls, though: Chrome 159 focuses a `<div tabindex=0>` and an `<a href>`
/// inside one and holds neither `:disabled`, so they take the claim here too.
/// (Before #3771 rinch held every node in the fieldset disabled.)
#[test]
fn a_press_on_a_control_inside_a_disabled_fieldset_claims_nothing() {
    let ids: Rc<std::cell::Cell<(u64, u64, u64)>> = Rc::new(std::cell::Cell::new((0, 0, 0)));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let block = "display: block; width: 120px; height: 24px";

        let fieldset = scope.create_element("fieldset");
        fieldset.set_attribute("style", "display: block");
        fieldset.set_attribute("disabled", "");
        // A `<button>`, not an `<input>`: a generic focusable by its tag, so
        // the walk reaches the focusable arm rather than the text engine.
        let control = scope.create_element("button");
        control.set_attribute("style", block);
        let plain = scope.create_element("div");
        plain.set_attribute("style", block);
        plain.set_attribute("tabindex", "0");
        let link = scope.create_element("a");
        link.set_attribute("style", block);
        link.set_attribute("href", "#x");
        fieldset.append_child(&control);
        fieldset.append_child(&plain);
        fieldset.append_child(&link);

        root.append_child(&fieldset);
        ids_in.set((control.node_id().0, plain.node_id().0, link.node_id().0));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (control, plain, link) = ids.get();

    // The fieldset does not reach a plain focusable or a link: both are Tab
    // stops and take a press's claim, as in Chrome.
    let order = app.collect_focusable_nodes();
    assert!(
        order.contains(&plain) && order.contains(&link) && !order.contains(&control),
        "Tab stops in a disabled fieldset: {order:?}"
    );
    click_center(&mut app, plain);
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(plain),
        "a tabindex node in a disabled fieldset takes the claim"
    );
    click_center(&mut app, link);
    assert_eq!(app.focus_target, FocusTarget::Node(link), "and a link");

    // The guarantee: its control does not — and the previous claim is
    // released rather than left stranded.
    click_center(&mut app, control);
    assert_eq!(
        app.focus_target,
        FocusTarget::None,
        "a control inside a <fieldset disabled> takes no claim from a press"
    );

    // …and the DOM `:focus` does not land on it either, so no ring is painted
    // on a control that owns no keyboard.
    let focused_node = app
        .doc
        .as_ref()
        .unwrap()
        .borrow()
        .tree
        .interaction
        .focused_node;
    assert_ne!(
        focused_node,
        Some(control),
        "and no :focus ring is painted on it"
    );
}

// ── the `"false"` spelling, on each route above ─────────────────────────────

/// The **edit-time** leg at the `"false"` spelling: a field that goes
/// `disabled="false"` while focused refuses the next key and releases the
/// keyboard (issue #612).
///
/// `a_field_that_goes_disabled_while_focused_stops_accepting_keys` and its two
/// neighbours all write the bare presence form, which is where the retired escape
/// and the new rule agree. This is the spelling where they differ, and it is
/// where the change bites hardest: before #612 that string *enabled* the field,
/// so the claim was retained and typing kept working.
#[test]
fn a_field_that_goes_disabled_false_while_focused_releases_the_keyboard() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "ab");
    assert_eq!(focused_text(&app), "ab", "typing works while enabled");
    log.borrow_mut().clear();

    set_attr(&mut app, ids.plain, "disabled", Some("false"));
    type_str(&mut app, "cd");

    assert_eq!(
        dom_value(&app, ids.plain),
        "ab",
        "`disabled=\"false\"` disables, so the next keystroke changes nothing"
    );
    assert_eq!(app.focus_target, FocusTarget::None, "and it releases");
    assert_eq!(app.focused_input_node_id, None);
    assert!(!app.has_focused_input());
    assert!(
        log.borrow().is_empty(),
        "and fires no oninput and no data-onchange: {:?}",
        log.borrow()
    );
}

/// `<fieldset disabled="false">` disables its subtree for **focus**, the first
/// `<legend>` excepted — the same rule the bare presence form gets, since both
/// route through `node_is_disabled`.
///
/// Its styling twin is
/// `rinch-dom/tests/it/style_and_selectors/computed_style_tests.rs::a_fieldset_disabled_false_styles_its_subtree_except_the_legend`,
/// which carries the Chrome measurement.
#[test]
fn a_fieldset_disabled_false_still_disables_its_subtree() {
    let (mut app, ids, _log) = mount_fixture();

    set_attr(&mut app, ids.fieldset, "disabled", Some("false"));
    let order = app.collect_focusable_nodes();

    assert!(
        !order.contains(&ids.in_fieldset),
        "a control below `<fieldset disabled=\"false\">` is not a Tab stop: {order:?}"
    );
    assert!(
        order.contains(&ids.in_legend),
        "and the first <legend>'s carve-out still applies: {order:?}"
    );

    click_center(&mut app, ids.in_fieldset);
    assert_eq!(app.focused_input_node_id, None, "and takes no claim");
}

/// `readonly="false"` on a `<textarea>` refuses text exactly as it does on an
/// `<input>` — `node_is_readonly` is tag-agnostic — while on a `<select>` it is
/// inert.
///
/// The `<textarea>` half is a behaviour change in its own right, and the reason
/// it is spelled out rather than left implied by the `<input>` fixture: #612's
/// prose speaks of `<input readonly="false">`, and a reader could reasonably
/// wonder whether the other text control followed.
///
/// The `<select>` half is unchanged by #612 and is here to bound the claim. HTML
/// gives `<select>` no `readonly`, and desktop never consults `node_is_readonly`
/// for one: the only caller chain is `focused_input_is_readonly` →
/// `handle_input_edit_command`, reachable only through `focused_input_node_id`,
/// which a `<select>` never sets — it takes `FocusTarget::Node` and its popup
/// owns the keyboard (issue #424).
#[test]
fn readonly_false_on_a_textarea_refuses_text_and_is_inert_on_a_select() {
    let log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let l1 = log.clone();
    let ta_h = register_input_handler(InputCallback::new(move |v: String| {
        l1.borrow_mut().push(format!("ta:{v}"));
    }));
    let l2 = log.clone();
    let sel_h = register_input_handler(InputCallback::new(move |v: String| {
        l2.borrow_mut().push(format!("sel:{v}"));
    }));

    let ids: Rc<Cell<(u64, u64)>> = Rc::new(Cell::new((0, 0)));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let ta = scope.create_element("textarea");
        ta.set_attribute("style", "display: block; width: 200px; height: 60px");
        ta.set_attribute("data-oninput", &ta_h.0.to_string());
        ta.set_attribute("readonly", "false");
        let sel = scope.create_element("select");
        sel.set_attribute("style", "display: block; width: 200px; height: 30px");
        sel.set_attribute("data-onchange", &sel_h.0.to_string());
        sel.set_attribute("readonly", "false");
        for (v, t) in [("a", "Alpha"), ("b", "Bravo")] {
            let o = scope.create_element("option");
            o.set_attribute("value", v);
            let txt = scope.create_text(t);
            o.append_child(&txt);
            sel.append_child(&o);
        }
        root.append_child(&ta);
        root.append_child(&sel);
        ids_in.set((ta.node_id().0, sel.node_id().0));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (ta, sel) = ids.get();

    // textarea: focuses, refuses text.
    click_center(&mut app, ta);
    assert_eq!(
        app.focused_input_node_id,
        Some(ta),
        "a read-only <textarea> still focuses"
    );
    type_str(&mut app, "xy");
    assert_eq!(
        focused_text(&app),
        "",
        "`readonly=\"false\"` on a <textarea> refuses text (#612)"
    );

    // select: readonly is not an HTML select attribute, and desktop ignores it.
    click_center(&mut app, sel);
    assert!(
        app.open_select.is_some(),
        "`readonly` is inert on a <select>: its popup still opens"
    );
    let pt = second_option_point(&app);
    click(&mut app, pt.0, pt.1);
    assert_eq!(
        *log.borrow(),
        vec!["sel:b".to_string()],
        "and the pick still commits"
    );
}

/// HTML `disabled` on an element that cannot be disabled does nothing
/// (#3874): a `<div disabled tabindex=0>`, a `<span disabled tabindex=0>`
/// and an `<a href disabled>` are Tab stops and take a press's claim, as in
/// Chrome 159 and Firefox 162. A `data-disabled` div, rinch's own attribute,
/// is neither (the positive control: the same walk does skip a disabled
/// node).
#[test]
fn disabled_off_a_form_control_leaves_the_element_focusable() {
    let ids: Rc<std::cell::Cell<[u64; 4]>> = Rc::new(std::cell::Cell::new([0; 4]));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let block = "display: block; width: 120px; height: 24px";
        let mut made = [0; 4];
        for (i, (tag, attr)) in [
            ("div", "disabled"),
            ("span", "disabled"),
            ("a", "disabled"),
            ("div", "data-disabled"),
        ]
        .into_iter()
        .enumerate()
        {
            let el = scope.create_element(tag);
            el.set_attribute("style", block);
            el.set_attribute(attr, "");
            if tag == "a" {
                el.set_attribute("href", "#x");
            } else {
                el.set_attribute("tabindex", "0");
            }
            root.append_child(&el);
            made[i] = el.node_id().0;
        }
        ids_in.set(made);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let [div, span, link, data_disabled] = ids.get();

    let order = app.collect_focusable_nodes();
    assert_eq!(order, vec![div, span, link], "Tab stops");
    for node in [div, span, link] {
        click_center(&mut app, node);
        assert_eq!(
            app.focus_target,
            FocusTarget::Node(node),
            "a press focuses it"
        );
    }
    click_center(&mut app, data_disabled);
    assert_eq!(
        app.focus_target,
        FocusTarget::None,
        "data-disabled is disabled"
    );
}
