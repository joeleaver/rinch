//! Disabled means disabled, and read-only means read-only (issue #315).
//!
//! `node_is_disabled` used to read only `data-disabled`, while the whole
//! component library writes the plain HTML `disabled` — so a
//! `TextInput { disabled: true }` was a Tab stop, took a click, and was fully
//! typable. There are three legs to that, and the third is the one that is
//! easy to miss: the field that goes disabled **while focused** stays typable
//! however carefully the focus paths are guarded, because nothing re-checks at
//! edit time.
//!
//! Read-only is the weaker neighbour and is tested here beside it precisely
//! because it is *not* the same rule: a read-only field focuses, moves its
//! caret, selects and copies — it refuses only the commands that change text.

use super::*;
use rinch_core::events::{InputCallback, register_input_handler};
use std::cell::Cell;

/// Ids captured at mount, in DOM order.
#[derive(Clone, Copy)]
struct Ids {
    plain: u64,
    disabled: u64,
    readonly: u64,
    data_disabled: u64,
    /// `disabled="false"` — **disabled**, like a browser (issue #612).
    disabled_false: u64,
    /// `readonly="false"` — **read-only**, for the same reason.
    readonly_false: u64,
    /// `data-disabled="false"` — rinch's own attribute, which keeps the escape.
    data_disabled_false: u64,
    in_fieldset: u64,
    in_legend: u64,
    select: u64,
    select_in_fieldset: u64,
    fieldset: u64,
}

/// One document holding every case: an ordinary `<input>`, a `disabled` one, a
/// `readonly` one, a `data-disabled` one (the old spelling, which must keep
/// working), the three `"false"` spellings — `disabled="false"` and
/// `readonly="false"`, which are **on** because HTML reads presence alone, and
/// `data-disabled="false"`, which is **off** because rinch's own attribute keeps
/// its escape (issue #612) — and a `<fieldset disabled>` wrapping one control in
/// its `<legend>` and one below.
fn mount_fixture() -> (RinchApp, Ids, Rc<RefCell<Vec<String>>>) {
    let log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let record = |tag: &'static str| {
        let log = log.clone();
        register_input_handler(InputCallback::new(move |v: String| {
            log.borrow_mut().push(format!("{tag}:{v}"));
        }))
    };
    let change = |tag: &'static str, log: &Rc<RefCell<Vec<String>>>| {
        let log = log.clone();
        register_input_handler(InputCallback::new(move |v: String| {
            log.borrow_mut().push(format!("{tag}:{v}"));
        }))
    };
    let plain_change = change("plain-change", &log);
    let handlers = [
        record("plain"),
        record("disabled"),
        record("readonly"),
        record("data-disabled"),
        record("disabled-false"),
        record("readonly-false"),
        record("data-disabled-false"),
        record("in-fieldset"),
        record("in-legend"),
        record("select-input"),
        record("select-change"),
    ];

    let ids: Rc<Cell<Option<Ids>>> = Rc::new(Cell::new(None));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let field = |scope: &mut RenderScope, handler: usize| {
            let n = scope.create_element("input");
            n.set_attribute("style", "width: 200px; height: 30px");
            n.set_attribute("data-oninput", &handler.to_string());
            n
        };
        let plain = field(scope, handlers[0].0);
        // A commit handler, so a suppressed `data-onchange` is observable as an
        // absence rather than assumed.
        plain.set_attribute("data-onchange", &plain_change.0.to_string());
        let disabled = field(scope, handlers[1].0);
        disabled.set_attribute("disabled", "");
        let readonly = field(scope, handlers[2].0);
        readonly.set_attribute("readonly", "");
        let data_disabled = field(scope, handlers[3].0);
        data_disabled.set_attribute("data-disabled", "");
        let disabled_false = field(scope, handlers[4].0);
        disabled_false.set_attribute("disabled", "false");
        let readonly_false = field(scope, handlers[5].0);
        readonly_false.set_attribute("readonly", "false");
        let data_disabled_false = field(scope, handlers[6].0);
        data_disabled_false.set_attribute("data-disabled", "false");

        // A `<select>` with the handlers any app with a change listener writes.
        // Starts **enabled** so a test can measure where its popup's options
        // land, then disable it and click the same place.
        let select = scope.create_element("select");
        select.set_attribute("style", "display: block; width: 200px; height: 30px");
        select.set_attribute("data-oninput", &handlers[9].0.to_string());
        select.set_attribute("data-onchange", &handlers[10].0.to_string());
        for (value, label) in [("a", "Alpha"), ("b", "Bravo")] {
            let opt = scope.create_element("option");
            opt.set_attribute("value", value);
            let t = scope.create_text(label);
            opt.append_child(&t);
            select.append_child(&opt);
        }

        let fieldset = scope.create_element("fieldset");
        fieldset.set_attribute("style", "width: 400px; height: 200px");
        fieldset.set_attribute("disabled", "");
        let legend = scope.create_element("legend");
        legend.set_attribute("style", "width: 300px; height: 40px");
        let in_legend = field(scope, handlers[8].0);
        legend.append_child(&in_legend);
        // A wrapper, so the inherited disable is tested through a level of
        // nesting rather than only parent-to-child.
        let wrapper = scope.create_element("div");
        wrapper.set_attribute("style", "width: 300px; height: 120px");
        let in_fieldset = field(scope, handlers[7].0);
        wrapper.append_child(&in_fieldset);
        // A `<select>` nested below the disabled fieldset — the guard asks
        // `node_is_disabled_in_tree`, not just the control's own attribute.
        let select_in_fieldset = scope.create_element("select");
        select_in_fieldset.set_attribute("style", "display: block; width: 200px; height: 30px");
        let fs_opt = scope.create_element("option");
        fs_opt.set_attribute("value", "x");
        let fs_text = scope.create_text("X");
        fs_opt.append_child(&fs_text);
        select_in_fieldset.append_child(&fs_opt);
        wrapper.append_child(&select_in_fieldset);
        fieldset.append_child(&legend);
        fieldset.append_child(&wrapper);

        for n in [
            &plain,
            &disabled,
            &readonly,
            &data_disabled,
            &disabled_false,
            &readonly_false,
            &data_disabled_false,
            &select,
        ] {
            root.append_child(n);
        }
        root.append_child(&fieldset);

        ids_in.set(Some(Ids {
            plain: plain.node_id().0,
            disabled: disabled.node_id().0,
            readonly: readonly.node_id().0,
            data_disabled: data_disabled.node_id().0,
            disabled_false: disabled_false.node_id().0,
            readonly_false: readonly_false.node_id().0,
            data_disabled_false: data_disabled_false.node_id().0,
            in_fieldset: in_fieldset.node_id().0,
            in_legend: in_legend.node_id().0,
            select: select.node_id().0,
            select_in_fieldset: select_in_fieldset.node_id().0,
            fieldset: fieldset.node_id().0,
        }));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let ids = ids.get().expect("node ids captured at mount");
    (app, ids, log)
}

fn key(app: &mut RinchApp, key: KeyCode, text: Option<&str>) {
    app.handle_event(
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: text.map(str::to_string),
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Unknown,
        },
        (800, 600),
        1.0,
    );
}

fn type_str(app: &mut RinchApp, text: &str) {
    for ch in text.chars() {
        key(app, KeyCode::KeyA, Some(&ch.to_string()));
    }
}

fn click(app: &mut RinchApp, x: f32, y: f32) {
    app.handle_event(
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        (800, 600),
        1.0,
    );
    app.handle_event(
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        },
        (800, 600),
        1.0,
    );
}

fn click_center(app: &mut RinchApp, id: u64) {
    let (x, y) = {
        let d = app.doc.as_ref().unwrap().borrow();
        let (ax, ay, w, h) = painted_element_box(&d.tree, id);
        (ax + w / 2.0, ay + h / 2.0)
    };
    app.handle_event(
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        (800, 600),
        1.0,
    );
    app.handle_event(
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        },
        (800, 600),
        1.0,
    );
}

/// Set (or clear) an attribute on a live node, the way a reactive prop would.
fn set_attr(app: &mut RinchApp, id: u64, name: &str, value: Option<&str>) {
    let doc = app.doc.as_ref().unwrap();
    let mut d = doc.borrow_mut();
    let node = d.tree.get_mut(id).expect("node is live");
    match value {
        Some(v) => {
            node.attributes.insert(name.to_string(), v.to_string());
        }
        None => {
            node.attributes.remove(name);
        }
    }
}

/// The `value` attribute a field actually displays — what survives the claim
/// being released, unlike `focused_input_state`.
fn dom_value(app: &RinchApp, id: u64) -> String {
    app.doc
        .as_ref()
        .unwrap()
        .borrow()
        .tree
        .get(id)
        .and_then(|n| n.attributes.get("value").cloned())
        .unwrap_or_default()
}

/// The centre of the open popup's **first** option — the fieldset's `<select>`
/// carries only one.
fn first_option_point(app: &RinchApp) -> (f32, f32) {
    let open = app.open_select.as_ref().expect("popup is open");
    let opt = open.option_ids[0];
    let d = app.doc.as_ref().unwrap().borrow();
    let (x, y, w, h) = painted_element_box(&d.tree, opt);
    (x + w / 2.0, y + h / 2.0)
}

/// The centre of the open popup's **second** option, measured from the live
/// panel — so a test clicks where the option actually is rather than at a
/// guessed coordinate that might land nowhere.
fn second_option_point(app: &RinchApp) -> (f32, f32) {
    let open = app.open_select.as_ref().expect("popup is open");
    let bravo = open.option_ids[1];
    let d = app.doc.as_ref().unwrap().borrow();
    let (x, y, w, h) = painted_element_box(&d.tree, bravo);
    (x + w / 2.0, y + h / 2.0)
}

fn focused_text(app: &RinchApp) -> String {
    app.focused_input_state
        .as_ref()
        .map(|s| s.document.to_text())
        .unwrap_or_default()
}

// ── 1. the Tab order ────────────────────────────────────────────────────────

/// The predicate in one assertion: only the enabled fields are Tab stops, and
/// the two disabled spellings are equally excluded.
#[test]
fn disabled_fields_are_not_tab_stops() {
    let (app, ids, _log) = mount_fixture();
    let order = app.collect_focusable_nodes();

    assert!(
        order.contains(&ids.plain),
        "the ordinary field is a Tab stop"
    );
    assert!(
        order.contains(&ids.readonly),
        "read-only is not disabled — it stays reachable"
    );
    assert!(
        order.contains(&ids.readonly_false),
        "read-only of any spelling stays reachable"
    );
    assert!(
        order.contains(&ids.data_disabled_false),
        "`data-disabled=\"false\"` is rinch's own escape and still opts out"
    );
    assert!(
        !order.contains(&ids.disabled),
        "the HTML spelling the component library writes must exclude: {order:?}"
    );
    assert!(
        !order.contains(&ids.data_disabled),
        "the old spelling still excludes: {order:?}"
    );
    assert!(
        !order.contains(&ids.disabled_false),
        "`disabled=\"false\"` is disabled — HTML has no falsey spelling, and a \
         browser agrees (#612): {order:?}"
    );
}

/// Tab walks past the disabled field rather than landing on it.
#[test]
fn tab_skips_a_disabled_field() {
    let (mut app, ids, _log) = mount_fixture();

    key(&mut app, KeyCode::Tab, None);
    assert_eq!(app.focused_input_node_id, Some(ids.plain));
    key(&mut app, KeyCode::Tab, None);
    assert_eq!(
        app.focused_input_node_id,
        Some(ids.readonly),
        "the disabled field between them is not a stop"
    );
}

// ── 2. the pointer claim ────────────────────────────────────────────────────

/// A press on a disabled field takes no input claim — and, just as important,
/// does not fall through to whatever encloses it.
#[test]
fn clicking_a_disabled_field_claims_nothing() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.disabled);

    assert_eq!(app.focused_input_node_id, None);
    assert_eq!(app.focus_target, FocusTarget::None);
    assert!(app.focused_input_state.is_none());
}

/// A disabled control takes no DOM `:focus` either. It owns no keyboard, so a
/// focus ring on it would be the style lying about who does — and the ring is
/// what the `.rinch-text-input:focus` rule paints, so this is visible.
#[test]
fn clicking_a_disabled_field_paints_no_focus_ring() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.plain);
    assert_eq!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .interaction
            .focused_node,
        Some(ids.plain),
        "an enabled field does take DOM focus, so the assertion below means \
         something"
    );

    click_center(&mut app, ids.disabled);

    assert_eq!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .interaction
            .focused_node,
        None,
        "a press on a disabled control leaves :focus nowhere"
    );
}

/// The control it *should* claim, for contrast — so the test above is not
/// passing because the click machinery is broken in the fixture.
#[test]
fn clicking_an_enabled_field_still_claims_it() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.plain);

    assert_eq!(app.focused_input_node_id, Some(ids.plain));
}

// ── 3. the edit path — the leg that is easy to skip ─────────────────────────

/// The whole point of the third leg. Focus an enabled field, type into it,
/// then have it go disabled under the caret (a reactive `disabled` prop). The
/// focus-side guards have already run and cannot help; only an edit-time check
/// stops the next keystroke.
#[test]
fn a_field_that_goes_disabled_while_focused_stops_accepting_keys() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "ab");
    assert_eq!(focused_text(&app), "ab", "typing works while enabled");

    set_attr(&mut app, ids.plain, "disabled", Some(""));
    type_str(&mut app, "cd");

    assert_eq!(
        dom_value(&app, ids.plain),
        "ab",
        "keys after the field went disabled must change nothing"
    );
    assert_eq!(
        *log.borrow(),
        vec!["plain:a".to_string(), "plain:ab".to_string()],
        "and must fire no oninput"
    );
}

/// …and the claim is **released**, the way a browser moves focus to the body.
/// Keeping an inert claim would leave a `:focus` ring on a control that owns
/// no keyboard, keep the OS IME enabled for it (`ime_state` reports
/// `enabled: true` for any `FocusTarget::Input`), and keep
/// `has_focused_input()` answering `true` — which is what an embed host routes
/// its keyboard on.
#[test]
fn a_field_that_goes_disabled_while_focused_releases_the_keyboard() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "ab");
    set_attr(&mut app, ids.plain, "disabled", Some(""));
    type_str(&mut app, "c");

    assert_eq!(app.focus_target, FocusTarget::None);
    assert_eq!(app.focused_input_node_id, None);
    assert!(app.focused_input_state.is_none());
    assert!(!app.has_focused_input());
    assert!(
        !app.ime_state().enabled,
        "and the OS input method is switched back off"
    );
    assert_eq!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .interaction
            .focused_node,
        None,
        "and no :focus ring is left behind"
    );
}

/// The release must **not** run the field's `data-onchange` commit. Everywhere
/// else that commit is load-bearing — a window blur retains the claim
/// precisely so alt-tabbing cannot fire it (#226) — but a control going
/// disabled is not the user committing an edit, and browsers dispatch no
/// `change` for it either.
#[test]
fn the_release_suppresses_the_change_commit() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "ab");
    log.borrow_mut().clear();

    set_attr(&mut app, ids.plain, "disabled", Some(""));
    type_str(&mut app, "c");
    assert_eq!(app.focus_target, FocusTarget::None, "it did release");

    assert!(
        log.borrow().is_empty(),
        "no data-onchange from a control going disabled: {:?}",
        log.borrow()
    );

    // The same field, blurred the ordinary way, *does* commit — so the
    // assertion above is a suppression and not a handler that never fires.
    let (mut app, ids, log) = mount_fixture();
    click_center(&mut app, ids.plain);
    type_str(&mut app, "ab");
    log.borrow_mut().clear();
    click_center(&mut app, ids.readonly);
    assert_eq!(
        *log.borrow(),
        vec!["plain-change:ab".to_string()],
        "an ordinary blur commits"
    );
}

/// Backspace and Delete go through the same choke point, so they are covered
/// by the same guard — pinned separately because "typing" is easy to read as
/// "insertion only".
#[test]
fn a_disabled_field_refuses_deletion_too() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "abc");
    set_attr(&mut app, ids.plain, "disabled", Some(""));

    key(&mut app, KeyCode::Backspace, None);
    key(&mut app, KeyCode::Delete, None);

    assert_eq!(dom_value(&app, ids.plain), "abc");
}

/// Enter is a commit boundary rather than an edit command, and it takes the
/// same route, so a disabled field does not fire `data-onchange` either.
#[test]
fn a_disabled_field_does_not_commit_on_enter() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.plain);
    type_str(&mut app, "x");
    log.borrow_mut().clear();
    set_attr(&mut app, ids.plain, "disabled", Some(""));

    key(&mut app, KeyCode::Enter, None);

    assert!(
        log.borrow().is_empty(),
        "no commit from a disabled field: {:?}",
        log.borrow()
    );
}

// ── 4. read-only: reachable, selectable, unchangeable ───────────────────────

/// A read-only field focuses and holds the claim — that is what separates it
/// from disabled.
#[test]
fn a_readonly_field_still_takes_focus() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.readonly);

    assert_eq!(app.focused_input_node_id, Some(ids.readonly));
}

/// …but refuses every command that would change its text.
#[test]
fn a_readonly_field_refuses_text_changes() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.readonly);
    type_str(&mut app, "nope");
    key(&mut app, KeyCode::Backspace, None);

    assert_eq!(focused_text(&app), "");
    assert!(
        log.borrow().is_empty(),
        "no oninput from a read-only field: {:?}",
        log.borrow()
    );
}

/// Selection and caret motion are *not* mutations, so they keep working — the
/// difference `EditCommand::mutates_text` exists to draw.
#[test]
fn a_readonly_field_still_selects() {
    let (mut app, ids, _log) = mount_fixture();

    // Give it text the way an app would (a `value` write), then focus it.
    set_attr(&mut app, ids.readonly, "value", Some("hello"));
    click_center(&mut app, ids.readonly);
    assert_eq!(focused_text(&app), "hello");

    app.handle_event(
        PlatformEvent::KeyDown {
            key: KeyCode::KeyA,
            logical_key: None,
            text: None,
            modifiers: Modifiers {
                ctrl: true,
                ..Default::default()
            },
            repeat: KeyRepeat::Unknown,
        },
        (800, 600),
        1.0,
    );

    let state = app.focused_input_state.as_ref().expect("still focused");
    assert!(
        state.selection.anchor != state.selection.head,
        "Ctrl+A selected the text of a read-only field"
    );
    assert_eq!(focused_text(&app), "hello", "and changed nothing");
}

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

// ── 7. the sixth route: a <select> popup is a whole interaction ─────────────

/// `handle_click`'s Phase 0.5 hit-tests for a `<select>`, opens its popup and
/// **returns** — ahead of every focus and claim gate the rest of this PR
/// installs. So a disabled `<select>` opened, let an option be picked, and
/// fired the app's change handler: a disabled control mutating application
/// state, which is the exact thing the PR title claims to prevent.
///
/// The repro is spatial, so it is built the way a user would hit it: measure
/// where the popup's second option lands while the control is enabled, close
/// it, disable the control, then click the control and that same point.
#[test]
fn a_disabled_select_neither_opens_nor_commits() {
    let (mut app, ids, log) = mount_fixture();

    // 1. Enabled: the popup opens and the option is where we think it is.
    click_center(&mut app, ids.select);
    assert!(app.is_select_open(), "the enabled control opens its popup");
    let option_pt = {
        let open = app.open_select.as_ref().expect("popup is open");
        let bravo = open.option_ids[1];
        let d = app.doc.as_ref().unwrap().borrow();
        let (x, y, w, h) = painted_element_box(&d.tree, bravo);
        (x + w / 2.0, y + h / 2.0)
    };
    key(&mut app, KeyCode::Escape, None);
    assert!(!app.is_select_open());
    log.borrow_mut().clear();

    // 2. Disabled: the same two clicks must do nothing at all.
    set_attr(&mut app, ids.select, "disabled", Some(""));
    click_center(&mut app, ids.select);
    assert!(!app.is_select_open(), "a disabled <select> opens no popup");
    click(&mut app, option_pt.0, option_pt.1);

    assert!(
        log.borrow().is_empty(),
        "a disabled <select> must not reach the app's handlers: {:?}",
        log.borrow()
    );
    assert_eq!(
        dom_value(&app, ids.select),
        "",
        "and must not write its own value"
    );
}

/// The guard sits on the popup's single constructor, so it holds for every
/// route in — not just the mouse one. Called directly, the way Enter/Space and
/// Alt+Down call it.
#[test]
fn the_popup_constructor_itself_refuses_a_disabled_control() {
    let (mut app, ids, _log) = mount_fixture();
    set_attr(&mut app, ids.select, "disabled", Some(""));

    app.open_select_popup(ids.select, 800.0, 600.0);

    assert!(!app.is_select_open());
    assert_eq!(app.focus_target, FocusTarget::None);
}

/// A `<select>` inside a disabled `<fieldset>` is disabled too, by the same
/// rule the rest of this PR applies — the guard asks
/// `node_is_disabled_in_tree`, not just the control's own attribute.
#[test]
fn a_select_in_a_disabled_fieldset_opens_nothing() {
    let (mut app, ids, _log) = mount_fixture();

    click_center(&mut app, ids.select_in_fieldset);
    assert!(!app.is_select_open(), "a click opens nothing");

    app.open_select_popup(ids.select_in_fieldset, 800.0, 600.0);
    assert!(!app.is_select_open(), "and neither does the constructor");
}

/// The other half of issue #447: the popup that is **already open** when the
/// control goes disabled.
///
/// `open_select_popup`'s guard closes the route *in*, and cannot close this
/// one — the popup already exists. `handle_open_select_click` consulted only
/// `open.disabled[idx]`, the per-**option** flag captured when the popup was
/// built, and never the `<select>`'s own live state. So a control disabled by
/// a reactive prop while its list was up still committed: it wrote `value` and
/// fired `oninput`/`onchange`, which is the same "disabled control mutates
/// application state" this file exists to prevent.
///
/// Both halves run against the same measured point in the same fixture, so a
/// pass cannot mean "the click missed the option": phase 1 commits `"b"` and
/// phase 2, disabled between the open and the click, must not.
///
/// Kills the mutant that drops the `commit_select` guard: without it phase 2
/// records `["select-input:b", "select-change:b"]` and `value` becomes `"b"`.
#[test]
fn a_select_disabled_while_open_commits_nothing() {
    // Where the second option lands, and proof that clicking it commits.
    let (mut app, ids, log) = mount_fixture();
    click_center(&mut app, ids.select);
    assert!(app.is_select_open(), "the enabled control opens its popup");
    let option_pt = second_option_point(&app);
    click(&mut app, option_pt.0, option_pt.1);
    assert_eq!(
        dom_value(&app, ids.select),
        "b",
        "positive control: the measured point really is option 2, and it commits"
    );
    assert_eq!(
        &*log.borrow(),
        &["select-input:b".to_string(), "select-change:b".to_string()],
        "positive control: the commit reaches the app's handlers"
    );

    // The same click, on a control disabled while its popup was open.
    let (mut app, ids, log) = mount_fixture();
    click_center(&mut app, ids.select);
    assert!(app.is_select_open());
    let option_pt = second_option_point(&app);
    set_attr(&mut app, ids.select, "disabled", Some(""));

    click(&mut app, option_pt.0, option_pt.1);

    assert!(
        log.borrow().is_empty(),
        "a <select> disabled while open must not reach the app's handlers: {:?}",
        log.borrow()
    );
    assert_eq!(
        dom_value(&app, ids.select),
        "",
        "and must not write its own value"
    );
    assert!(
        !app.is_select_open(),
        "the orphaned popup is dismissed rather than left up to be clicked again"
    );
}

/// The guard sits on the commit's single constructor, so it holds for the
/// keyboard route too — `Enter` on the highlighted option, which reaches
/// `commit_select` without passing through `handle_open_select_click`.
///
/// Kills the mutant that guards only the mouse path (an early return in
/// `handle_open_select_click` instead of in `commit_select`): this test still
/// commits `"a"` under it.
#[test]
fn the_commit_itself_refuses_a_disabled_control() {
    // Positive control: Enter on the highlighted option commits while enabled.
    let (mut app, ids, log) = mount_fixture();
    click_center(&mut app, ids.select);
    assert!(app.is_select_open());
    key(&mut app, KeyCode::Enter, None);
    assert_eq!(
        dom_value(&app, ids.select),
        "a",
        "positive control: Enter commits the highlighted option"
    );
    assert_eq!(
        &*log.borrow(),
        &["select-input:a".to_string()],
        "positive control: oninput fires (onchange does not — the value did not change)"
    );

    let (mut app, ids, log) = mount_fixture();
    click_center(&mut app, ids.select);
    assert!(app.is_select_open());
    set_attr(&mut app, ids.select, "disabled", Some(""));

    key(&mut app, KeyCode::Enter, None);

    assert!(
        log.borrow().is_empty(),
        "Enter on a disabled control commits nothing: {:?}",
        log.borrow()
    );
    assert_eq!(dom_value(&app, ids.select), "");
}

/// The commit guard asks `node_is_disabled_in_tree`, not `node_is_disabled`,
/// so a `<select>` disabled by an enclosing `<fieldset>` refuses too.
///
/// This is the canonical shape rather than a contrived one: a form disables a
/// whole `<fieldset>` on submit while one of its combo boxes is still open,
/// and the click already in flight lands on an option. The select's *own*
/// attributes never change, so a guard reading only them sees an enabled
/// control and commits.
///
/// There is repo precedent for pinning exactly this distinction — the
/// `resolve_click_focus` test below exists because that call "was one merge
/// away" from the weaker predicate.
///
/// Kills swapping `node_is_disabled_in_tree` for `node_is_disabled` in
/// `commit_select`: the value becomes `"x"` and the popup closes as a normal
/// commit.
#[test]
fn a_select_disabled_by_its_fieldset_commits_nothing() {
    // Positive control: with the fieldset enabled, this exact click commits.
    let (mut app, ids, _log) = mount_fixture();
    set_attr(&mut app, ids.fieldset, "disabled", None);
    click_center(&mut app, ids.select_in_fieldset);
    assert!(
        app.is_select_open(),
        "positive control: an enabled fieldset lets its select open"
    );
    let option_pt = first_option_point(&app);
    click(&mut app, option_pt.0, option_pt.1);
    assert_eq!(
        dom_value(&app, ids.select_in_fieldset),
        "x",
        "positive control: the measured point is the option, and it commits"
    );

    // The real case: the fieldset goes disabled while the popup is up.
    let (mut app, ids, _log) = mount_fixture();
    set_attr(&mut app, ids.fieldset, "disabled", None);
    click_center(&mut app, ids.select_in_fieldset);
    assert!(app.is_select_open());
    let option_pt = first_option_point(&app);
    set_attr(&mut app, ids.fieldset, "disabled", Some(""));

    click(&mut app, option_pt.0, option_pt.1);

    assert_eq!(
        dom_value(&app, ids.select_in_fieldset),
        "",
        "a <select> disabled by its fieldset must not write its value"
    );
    assert!(!app.is_select_open(), "and the orphaned popup is dismissed");
}

// ── 8. IME composes nothing into a disabled field ──────────────────────────

/// `dispatch_input_ime`'s `Preedit` arm writes `data-preedit` straight to the
/// DOM without consulting `live_focused_input_handler`, so it sat outside
/// every gate this PR installs: a preedit painted into a disabled field and —
/// since `Commit` *is* gated — could never resolve.
#[test]
fn a_disabled_field_composes_nothing() {
    let (mut app, ids, log) = mount_fixture();

    click_center(&mut app, ids.plain);
    set_attr(&mut app, ids.plain, "disabled", Some(""));

    app.handle_event(
        PlatformEvent::Ime(rinch_platform::ImeEvent::Preedit {
            text: "\u{3053}".into(),
            cursor: None,
        }),
        (800, 600),
        1.0,
    );

    let preedit = app
        .doc
        .as_ref()
        .unwrap()
        .borrow()
        .tree
        .get(ids.plain)
        .and_then(|n| n.attributes.get("data-preedit").cloned());
    assert!(
        preedit.is_none(),
        "no preedit paints into a disabled field: {preedit:?}"
    );
    assert_eq!(
        app.focus_target,
        FocusTarget::None,
        "and the IME event releases the claim through the same path a \
         keystroke would, so the two orders agree"
    );
    assert!(log.borrow().len() <= 1, "no commit: {:?}", log.borrow());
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

/// A **generic focusable** inside a `<fieldset disabled>` takes no claim from a
/// pointer press either.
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
/// every other disabled control fails both. So this is the one test that can
/// tell them apart, and without it the difference is invisible.
#[test]
fn a_press_on_a_focusable_inside_a_disabled_fieldset_claims_nothing() {
    let ids: Rc<std::cell::Cell<(u64, u64)>> = Rc::new(std::cell::Cell::new((0, 0)));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");

        // Enabled control outside the fieldset, as the control case: the same
        // markup must still claim when nothing disables it.
        let free = scope.create_element("div");
        free.set_attribute("style", "display: block; width: 120px; height: 24px");
        free.set_attribute("tabindex", "0");

        let fieldset = scope.create_element("fieldset");
        fieldset.set_attribute("style", "display: block");
        fieldset.set_attribute("disabled", "");
        // Not an `<input>` — a plain `tabindex` node, so the walk reaches the
        // focusable arm rather than short-circuiting on `data-oninput`.
        let inside = scope.create_element("div");
        inside.set_attribute("style", "display: block; width: 120px; height: 24px");
        inside.set_attribute("tabindex", "0");
        fieldset.append_child(&inside);

        root.append_child(&free);
        root.append_child(&fieldset);
        ids_in.set((free.node_id().0, inside.node_id().0));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (free, inside) = ids.get();

    // Control: the same shape outside the fieldset does claim.
    click_center(&mut app, free);
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(free),
        "an enabled tabindex node still takes the claim"
    );

    // The guarantee: inside a disabled fieldset it does not — and the previous
    // claim is released rather than left stranded.
    click_center(&mut app, inside);
    assert_eq!(
        app.focus_target,
        FocusTarget::None,
        "a focusable inside a <fieldset disabled> takes no claim from a press"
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
        Some(inside),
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
