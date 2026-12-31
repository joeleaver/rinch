//! Who has the keyboard, what is selected and what Ctrl+C copies, for every
//! kind of holder and every gesture: the table of
//! `docs/internals/focus-and-keyboard.md` ("The selection and the keyboard"),
//! row by row through the event path (#3985).

use super::hit_testing::painted_element_box;
use super::text_selection_across_tests::{drag, highlighted, node, press, release};
use super::*;
use crate::focus_registry::{FocusEntry, register_focus_target};
use rinch_core::Component;
use rinch_editor_core::Selection;

const VP: (u32, u32) = (800, 600);

struct Page {
    app: RinchApp,
    editor: crate::editor::EditorHandle,
    surface: crate::render_surface::RenderSurfaceHandle,
}

fn page() -> Page {
    let editor = crate::editor::create_editor();
    assert!(editor.load_html(r#"<p>edited</p><div data-pm-type="embed" data-sheet="s"></div>"#));
    editor
        .register_node_view(crate::editor::NodeViewSpec::new(
            "embed",
            |s: &mut RenderScope, _| {
                let root = s.create_element("div");
                root.set_attribute("style", "padding: 8px 0");
                let text = s.create_element("p");
                text.set_attribute("id", "island");
                text.set_attribute("style", "user-select: text; margin: 0");
                text.append_child(&s.create_text("island text"));
                root.append_child(&text);
                root
            },
        ))
        .keep();
    let surface = crate::render_surface::create_render_surface();
    let (ed, sf) = (editor.clone(), surface.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "user-select: text; font: 16px/20px sans-serif; width: 600px",
        );
        let html = scope.create_element("div");
        html.set_inner_html(
            r#"<p id="page">page text</p><button id="button" style="display: block">Press</button>
               <input id="input" value="field" style="display: block; width: 200px; height: 30px">
               <p id="nofocus" data-nofocus>kept out</p>"#,
        );
        root.append_child(&html);
        // An app's click handler, as a message in a list has.
        let clicked = scope.create_element("p");
        clicked.set_attribute("id", "clicked");
        let rid = scope.register_handler(|| {});
        clicked.set_attribute("data-rid", &rid.0.to_string());
        clicked.append_child(&scope.create_text("clicked text"));
        root.append_child(&clicked);
        // A widget that draws its own text and takes an input method.
        let widget = scope.create_element("div");
        widget.set_attribute("tabindex", "0");
        widget.set_attribute("id", "widget");
        widget.append_child(&scope.create_text("widget text"));
        register_focus_target(&widget, FocusEntry::new().on_ime(|_| {}));
        root.append_child(&widget);
        let host = ed.mount(scope);
        host.set_attribute("id", "editor");
        host.set_attribute("style", "width: 400px");
        root.append_child(&host);
        let canvas = crate::render_surface::RenderSurface {
            surface: Some(sf.clone()),
            ..Default::default()
        };
        let canvas = canvas.render(scope, &[]);
        canvas.set_attribute("id", "surface");
        canvas.set_attribute("style", "display: block; width: 400px; height: 40px");
        root.append_child(&canvas);
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    Page {
        app,
        editor,
        surface,
    }
}

#[derive(Clone, Copy, Debug)]
enum Do {
    /// `focus()` from code.
    Focus(&'static str),
    Press(&'static str),
    RightPress(&'static str),
    /// Over the whole line.
    Drag(&'static str),
    /// On the first word.
    Double(&'static str),
    Key(KeyCode),
    CtrlA,
    ShiftLeft,
    Type(&'static str),
}
use Do::*;

impl Page {
    fn id(&self, name: &str) -> u64 {
        if name != "edited" {
            return node(&self.app, name);
        }
        let d = self.app.doc.as_ref().unwrap().borrow();
        let paragraph =
            |n: &rinch_dom::node::Node| n.attributes().get("data-pm-type") == Some("paragraph");
        let found = d.tree.nodes.iter().find(|(_, n)| paragraph(n));
        found.expect("the editor's paragraph").0
    }

    /// `dx` along the first line of `name`.
    fn at(&self, name: &str, dx: f32) -> (f32, f32) {
        let id = self.id(name);
        let d = self.app.doc.as_ref().unwrap().borrow();
        let (x, y, _, _) = painted_element_box(&d.tree, id);
        (x + dx, y + 10.0)
    }

    fn key(&mut self, key: KeyCode, text: Option<&str>, modifiers: Modifiers) {
        let event = PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: text.map(str::to_string),
            modifiers,
            repeat: KeyRepeat::Fresh,
        };
        self.app.handle_event(event, VP, 1.0);
        let event = PlatformEvent::KeyUp {
            key,
            logical_key: None,
            modifiers,
        };
        self.app.handle_event(event, VP, 1.0);
    }

    fn ctrl(&mut self, key: KeyCode) {
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        self.key(key, None, ctrl);
    }

    fn run(&mut self, step: Do) {
        match step {
            Focus(name) => {
                let id = rinch_core::dom::NodeId(self.id(name));
                let doc: Rc<RefCell<dyn rinch_core::dom::DomDocument>> =
                    self.app.doc.clone().unwrap();
                rinch_core::dom::NodeHandle::new(id, Rc::downgrade(&doc)).focus();
                self.app.drain_focus_requests(true);
            }
            Press(name) => {
                let p = self.at(name, 30.0);
                press(&mut self.app, p);
                release(&mut self.app, p);
            }
            RightPress(name) => {
                let ((x, y), button) = (self.at(name, 5.0), MouseButton::Right);
                for event in [
                    PlatformEvent::MouseDown { x, y, button },
                    PlatformEvent::MouseUp { x, y, button },
                ] {
                    self.app.handle_event(event, VP, 1.0);
                }
            }
            Drag(name) => {
                let (from, to) = (self.at(name, 0.0), self.at(name, 180.0));
                press(&mut self.app, from);
                drag(&mut self.app, to);
                release(&mut self.app, to);
            }
            Double(name) => {
                let p = self.at(name, 5.0);
                for _ in 0..2 {
                    press(&mut self.app, p);
                    release(&mut self.app, p);
                }
            }
            Key(key) => self.key(key, None, Modifiers::default()),
            CtrlA => self.ctrl(KeyCode::KeyA),
            ShiftLeft => {
                let shift = Modifiers {
                    shift: true,
                    ..Modifiers::default()
                };
                self.key(KeyCode::ArrowLeft, None, shift);
            }
            Type(text) => self.key(KeyCode::KeyX, Some(text), Modifiers::default()),
        }
        self.app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    }

    fn focused(&self) -> &'static str {
        match self.app.focus_target {
            FocusTarget::None => "",
            FocusTarget::Surface(id) if id == self.surface.id() => "surface",
            FocusTarget::Input(id) | FocusTarget::Editor(id) | FocusTarget::Node(id) => {
                ["button", "input", "widget", "editor"]
                    .into_iter()
                    .find(|name| node(&self.app, name) == id)
                    .unwrap_or("another node")
            }
            _ => "another target",
        }
    }

    /// What Ctrl+C puts on the clipboard; the editor's copy is written by the
    /// clipboard's own thread, after a marker written the same way.
    fn copied(&mut self) -> String {
        rinch_clipboard::clear().unwrap();
        self.ctrl(KeyCode::KeyC);
        let read = || rinch_clipboard::paste_text().unwrap_or_default();
        for _ in 0..50 {
            if !read().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        read()
    }
}

/// `(gestures, who has the keyboard then, what Ctrl+C copies)`; a copy ending
/// in `…` is only the start of it.
type Row = (&'static [Do], &'static str, &'static str);

const TABLE: &[Row] = &[
    // Nothing focused.
    (&[Drag("page")], "", "page text"),
    (&[CtrlA], "", "page text…"),
    // A button: the page's selection is no business of its.
    (&[Focus("button"), Drag("page")], "", "page text"),
    (&[Focus("button"), CtrlA], "button", "page text…"),
    (&[Drag("page"), Press("button")], "button", "page text"),
    (&[Drag("page"), Focus("button")], "button", "page text"),
    // A field.
    (&[Focus("input"), CtrlA], "input", "field"),
    (
        &[Focus("input"), CtrlA, Focus("button"), Focus("input")],
        "input",
        "field",
    ),
    (&[Focus("input"), CtrlA, Drag("page")], "", "page text"),
    (&[Focus("input"), CtrlA, Drag("nofocus")], "input", "field"),
    (&[Drag("page"), Press("input")], "input", ""),
    (&[CtrlA, Focus("input"), CtrlA], "input", "field"),
    (
        &[CtrlA, Focus("button"), Key(KeyCode::Tab), CtrlA],
        "input",
        "field",
    ),
    // A widget with an input method, and its own text.
    (&[Drag("widget")], "widget", "widget text"),
    (&[Focus("widget"), Drag("widget")], "widget", "widget text"),
    (&[Focus("widget"), Double("widget")], "widget", "widget"),
    (&[Focus("widget"), CtrlA], "widget", "widget text"),
    (
        &[Double("widget"), RightPress("widget")],
        "widget",
        "widget",
    ),
    // The focus goes to a menu and comes back.
    (
        &[Double("widget"), Focus("button"), Focus("widget")],
        "widget",
        "widget",
    ),
    (&[Focus("widget"), Drag("page")], "", "page text"),
    (&[Focus("widget"), Drag("nofocus")], "widget", ""),
    (&[Drag("page"), Focus("widget")], "widget", ""),
    (&[CtrlA, Press("widget")], "widget", ""),
    // An editor.
    (&[Double("edited")], "editor", "edited"),
    (&[Double("edited"), Drag("page")], "", "page text"),
    (&[Double("edited"), Drag("clicked")], "", "clicked text"),
    (&[Double("edited"), Drag("nofocus")], "editor", "edited"),
    (
        &[Double("edited"), RightPress("edited"), Key(KeyCode::Escape)],
        "editor",
        "edited",
    ),
    (&[Drag("page"), Press("edited")], "editor", ""),
    (&[CtrlA, Focus("editor")], "editor", ""),
    // Text a node view of the editor draws.
    (&[Drag("island")], "editor", "island text"),
    (&[Double("edited"), Drag("island")], "editor", "island text"),
    (&[Double("edited"), Double("island")], "editor", "island"),
    (
        &[Double("island"), Focus("button"), Focus("editor")],
        "editor",
        "island",
    ),
    (&[Drag("island"), Press("edited")], "editor", ""),
    (&[Drag("island"), CtrlA], "editor", "edited…"),
    (
        &[Double("edited"), Drag("island"), ShiftLeft],
        "editor",
        "d",
    ),
    (&[Drag("island"), Drag("page")], "", "page text"),
    // A render surface.
    (&[Press("surface"), CtrlA], "surface", "page text…"),
    (&[Press("surface"), Drag("page")], "", "page text"),
    (&[Drag("page"), Press("surface")], "surface", "page text"),
];

#[test]
fn the_selection_and_the_keyboard_go_together_as_in_chrome() {
    let _lock = super::text_context_menu_tests::clipboard_lock();
    let mut wrong = Vec::new();
    for &(steps, focus, copy) in TABLE {
        let mut p = page();
        for &step in steps {
            p.run(step);
        }
        let focused = p.focused();
        // One selection is shown: the page's paragraph, the widget's or the
        // node view's text, or the editor's own.
        let shown = [
            highlighted(&p.app, "page").is_some(),
            highlighted(&p.app, "widget").is_some() && !copy.starts_with("page"),
            highlighted(&p.app, "island").is_some() && !copy.starts_with("page"),
            focused == "editor" && !p.editor.selection().is_empty(),
        ];
        let shown = shown.into_iter().filter(|s| *s).count();
        let page_shown = highlighted(&p.app, "page").is_some();
        let copied = p.copied();
        let same = match copy.strip_suffix('…') {
            Some(start) => copied.starts_with(start) && copied.len() > start.len(),
            None => copied == copy,
        };
        if focused != focus || !same || shown > 1 || page_shown != copy.starts_with("page") {
            wrong.push(format!(
                "{steps:?}: focus {focused:?}, copied {copied:?}, {shown} shown; \
                 expected {focus:?}, {copy:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // Typing goes on where the editor's caret was, and replaces nothing.
    // After Ctrl+A that caret is behind the embed, in no text.
    for selected in [&[Double("edited")][..], &[Focus("editor"), CtrlA]] {
        let mut p = page();
        for &step in selected.iter().chain(&[Drag("island"), Type("x")]) {
            p.run(step);
        }
        let doc = p.editor.doc();
        assert_eq!(doc.child(0).child(0).text(), Some("editedx"));
    }

    // The node whose view draws the text stays selected with it.
    let mut p = page();
    let embed = Selection::node_at(&p.editor.doc(), rinch_editor_core::Pos(8)).unwrap();
    p.run(Focus("editor"));
    p.editor.set_selection(embed.clone());
    p.run(Drag("island"));
    assert_eq!(p.editor.selection(), embed);
    assert_eq!(
        (p.focused(), p.copied().as_str()),
        ("editor", "island text")
    );
}
