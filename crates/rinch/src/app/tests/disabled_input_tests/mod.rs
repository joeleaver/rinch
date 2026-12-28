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

mod fieldset_and_spellings;
mod focus_and_edit;
mod select_and_ime;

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
            node.write_attribute(name, v);
        }
        None => {
            node.erase_attribute(name);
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
        .and_then(|n| n.attributes().get("value").map(str::to_owned))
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
