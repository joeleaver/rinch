//! Spelling in the text context menu (#2862, stage 3), driven through the
//! real `PlatformEvent` path: a right press on a word the spellchecker marked
//! selects it and opens the menu with its suggestions on top, then "Add to
//! dictionary", then Cut / Copy / Paste / Select all, as Chrome 158 does
//! (measured: `docs/internals/spellcheck.md`, "The context menu").
//!
//! Every test checks against the vendored `en_TEST` dictionary (never the
//! host's) with the checking thread's jobs inline, so marks and suggestions
//! are there as soon as they are asked for. The words sit off the field's
//! edges ("the helo wrld": the marked word starts at byte 4, not 0). Text
//! geometry pins the local fonts, so every field declares its font and line
//! height.

mod choosing;
mod late;
mod rows;

use super::*;
use rinch_core::Component;
use rinch_core::dom::NodeId;
use rinch_core::events::{InputCallback, register_input_handler};
use rinch_editor_core::Pos;
use rinch_spell::runtime::{self as spell, SpellcheckConfig};
use rinch_spell::{HunspellChecker, PersonalDictionary, SpellChecker};
use std::sync::{Arc, Mutex};

const AFF: &[u8] = include_bytes!("../../../../rinch-spell/tests/fixtures/en_TEST.aff");
const DIC: &[u8] = include_bytes!("../../../../rinch-spell/tests/fixtures/en_TEST.dic");
const VP: (u32, u32) = (800, 600);
const FIELD: &str = "display: block; width: 400px; height: 30px; font-size: 16px; \
                     line-height: 20px; font-family: sans-serif";
const EDITOR: &str = "width: 400px; height: 120px; font-size: 16px; line-height: 24px; \
                      font-family: sans-serif";

fn checker() -> HunspellChecker {
    HunspellChecker::from_bytes("en_TEST", AFF, DIC).unwrap()
}

fn configure(config: SpellcheckConfig) {
    spell::set_inline_jobs(true);
    spell::set_config(config.debounce_ms(0));
}

fn default_config() -> SpellcheckConfig {
    SpellcheckConfig::new().checker(checker())
}

type Log = Rc<RefCell<Vec<String>>>;

/// What a page holds: its fields by name, and its editor (when it has one).
struct Page {
    app: RinchApp,
    fields: Vec<u64>,
    editor: Option<crate::editor::EditorHandle>,
    log: Log,
}

/// A page with one field per `(tag, value)`, each logging its `oninput` as
/// `"<index>:<value>"`, and an `Editor` holding `editor_html` if given, whose
/// `on_change` logs `"editor"`.
fn page(fields: &[(&'static str, &'static str)], editor_html: Option<&'static str>) -> Page {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let handlers: Vec<usize> = (0..fields.len())
        .map(|i| {
            let log = log.clone();
            register_input_handler(InputCallback::new(move |v: String| {
                log.borrow_mut().push(format!("{i}:{v}"));
            }))
            .0
        })
        .collect();
    let fields_in: Vec<(&'static str, &'static str)> = fields.to_vec();
    type Slot = Rc<RefCell<(Vec<u64>, Option<crate::editor::EditorHandle>)>>;
    let slot: Slot = Rc::new(RefCell::new((Vec::new(), None)));
    let slot_in = slot.clone();
    let log_in = log.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "padding: 20px 30px");
        let mut ids = Vec::new();
        for (i, (tag, value)) in fields_in.iter().enumerate() {
            let f = scope.create_element(tag);
            f.set_attribute("style", FIELD);
            f.set_attribute("value", value);
            f.set_attribute("data-oninput", &handlers[i].to_string());
            root.append_child(&f);
            ids.push(f.node_id().0);
        }
        let mut editor = None;
        if let Some(html) = editor_html {
            let handle = crate::editor::create_editor();
            handle.load_html(html);
            let log = log_in.clone();
            handle.on_change(move || log.borrow_mut().push("editor".into()));
            let container = crate::editor::Editor {
                editor: Some(handle.clone()),
                ..Default::default()
            }
            .render(scope, &[]);
            container.set_attribute("style", EDITOR);
            root.append_child(&container);
            editor = Some(handle);
        }
        *slot_in.borrow_mut() = (ids, editor);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (fields, editor) = slot.borrow_mut().clone();
    Page {
        app,
        fields,
        editor,
        log,
    }
}

fn ev(app: &mut RinchApp, event: PlatformEvent) -> Vec<AppAction> {
    let actions = app.handle_event(event, VP, 1.0);
    app.run_deferred_work();
    actions
}

fn press(app: &mut RinchApp, (x, y): (f32, f32), button: MouseButton) -> Vec<AppAction> {
    let mut actions = ev(app, PlatformEvent::MouseDown { x, y, button });
    actions.extend(ev(app, PlatformEvent::MouseUp { x, y, button }));
    app.resolve_and_repaint(800.0, 600.0);
    actions
}

fn key_with(app: &mut RinchApp, key: KeyCode, modifiers: Modifiers) {
    ev(
        app,
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: None,
            modifiers,
            repeat: KeyRepeat::Unknown,
        },
    );
    ev(
        app,
        PlatformEvent::KeyUp {
            key,
            logical_key: None,
            modifiers,
        },
    );
    app.resolve_and_repaint(800.0, 600.0);
}

fn undo(app: &mut RinchApp) {
    let primary = Modifiers {
        ctrl: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Default::default()
    };
    key_with(app, KeyCode::KeyZ, primary);
}

/// The middle of bytes `from..to` of field `id`'s text, in window px.
fn field_point(app: &mut RinchApp, id: u64, from: usize, to: usize) -> (f32, f32) {
    let doc = app.doc.clone().unwrap();
    let d = doc.borrow();
    let mut caret = |offset| {
        RinchApp::input_caret_rect_with_affinity(
            &d.tree,
            &mut app.hit_test_font_cx,
            &mut app.hit_test_layout_cx,
            id,
            offset,
            rinch_core::dom::CaretAffinity::Downstream,
        )
        .unwrap()
    };
    let (a, b) = (caret(from), caret(to));
    ((a.0 + b.0) / 2.0, a.1 + a.3 / 2.0)
}

/// Inside the editor's document range `from..to` (one line), in window px.
fn editor_point(
    app: &RinchApp,
    h: &crate::editor::EditorHandle,
    from: usize,
    to: usize,
) -> (f32, f32) {
    let (x1, y, height) = app.editor_caret_point(h, Pos(from)).unwrap();
    let (x2, _, _) = app.editor_caret_point(h, Pos(to)).unwrap();
    ((x1 + x2) / 2.0, y + height / 2.0)
}

/// Start checking field `id` the way a user does (a press in it), and let
/// the result land.
fn activate(app: &mut RinchApp, id: u64) {
    let (x, y, w, h) = painted_element_box(&app.doc.as_ref().unwrap().borrow().tree, id);
    press(app, (x + w - 4.0, y + h / 2.0), MouseButton::Left);
}

/// The words field `id` shows marked.
fn field_marks(app: &mut RinchApp, id: u64) -> Vec<String> {
    while app.run_deferred_work() > 0 {}
    let d = app.doc.as_ref().unwrap().borrow();
    d.spelling_marks(id)
        .map(|m| {
            m.ranges
                .iter()
                .map(|r| m.text[r.clone()].to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// The words the editor shows marked, in order.
fn editor_marks(h: &crate::editor::EditorHandle) -> Vec<String> {
    h.misspellings().into_iter().map(|m| m.word).collect()
}

/// The editor's text (one paragraph in these tests).
fn editor_text(h: &crate::editor::EditorHandle) -> String {
    let doc = h.doc();
    let mut out = String::new();
    doc.nodes_between(0, doc.content_size(), &mut |n, _, _| {
        if let Some(t) = n.text() {
            out.push_str(t);
        }
        true
    });
    out
}

/// The field's `(value, selection)` as its editable state holds them.
fn field(app: &RinchApp) -> (String, usize, usize) {
    let s = app.focused_input_state.as_ref().unwrap();
    (
        s.document.to_text(),
        s.selection.start().0,
        s.selection.end().0,
    )
}

/// The open menu's rows as `(action, enabled)`, in menu order.
fn rows(app: &RinchApp) -> Vec<(TextEditAction, bool)> {
    app.open_text_menu
        .as_ref()
        .map(|m| m.items.iter().map(|r| (r.action, r.enabled)).collect())
        .unwrap_or_default()
}

/// What the open panel shows, top to bottom: each row's label (a disabled
/// row's in brackets) and `"--"` for a separator, as laid out (a hidden node
/// has no box).
fn panel_lines(app: &RinchApp) -> Vec<String> {
    let open = app.open_text_menu.as_ref().expect("the menu is open");
    let d = app.doc.as_ref().unwrap().borrow();
    let panel = d.tree.get(open.panel_id).unwrap();
    let mut out = Vec::new();
    for &child in &panel.children {
        let n = d.tree.get(child).unwrap();
        if n.layout.height <= 0.0 {
            continue;
        }
        let class = n
            .attributes()
            .get("class")
            .map(str::to_owned)
            .unwrap_or_default();
        if class.contains("rinch-tcm-sep") {
            out.push("--".to_string());
            continue;
        }
        let label = n
            .children
            .first()
            .map(|&l| rinch_dom::testing::get_text_content(&d.tree, l))
            .unwrap_or_default();
        out.push(if n.attributes().contains_key("data-disabled") {
            format!("[{label}]")
        } else {
            label
        });
    }
    out
}

fn row_point(app: &RinchApp, action: TextEditAction) -> (f32, f32) {
    let id = app
        .open_text_menu
        .as_ref()
        .and_then(|m| m.items.iter().find(|r| r.action == action))
        .map(|r| r.node_id)
        .expect("the menu has the row");
    let (x, y, w, h) = painted_element_box(&app.doc.as_ref().unwrap().borrow().tree, id);
    (x + w / 2.0, y + h / 2.0)
}

const EDIT_ROWS: [TextEditAction; 4] = [
    TextEditAction::Cut,
    TextEditAction::Copy,
    TextEditAction::Paste,
    TextEditAction::SelectAll,
];

/// The edit rows' labels as the panel shows them.
fn edit_lines() -> Vec<String> {
    edit_lines_for(true)
}

/// The edit rows as drawn: Cut and Copy need a selection, and all three
/// clipboard rows need the `clipboard` feature.
fn edit_lines_for(selection: bool) -> Vec<String> {
    let clipboard = cfg!(feature = "clipboard");
    let line = |l: &str, on: bool| if on { l.to_string() } else { format!("[{l}]") };
    vec![
        line("Cut", clipboard && selection),
        line("Copy", clipboard && selection),
        line("Paste", clipboard),
        "--".into(),
        "Select all".into(),
    ]
}

fn highlighted(app: &RinchApp) -> Option<TextEditAction> {
    let m = app.open_text_menu.as_ref()?;
    m.highlighted.map(|i| m.items[i].action)
}
