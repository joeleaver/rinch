//! Who has the keyboard after a press on a draggable and its release, when the
//! page changes, a drag starts or the app moves the focus in between.
//!
//! The answers are Chrome 159's, measured with real mouse and touch input,
//! but for one, marked: a `focus()` in `onmousedown` wins over a mouse's press
//! in rinch, on a draggable as anywhere else.

use super::*;
use crate::render_surface::{
    SurfacePointer, SurfacePointerKind, create_render_surface, set_current_pointer,
};
use rinch_core::events::{InputCallback, register_handler, register_input_handler};
use std::cell::{Cell, RefCell};

const VP: (u32, u32) = (800, 600);

/// ```text
/// search, other (fields)
/// editor
/// row (draggable)
///   label
/// ```
#[derive(Clone)]
struct Page {
    search: NodeHandle,
    other: NodeHandle,
    editor: NodeHandle,
    row: NodeHandle,
    label: NodeHandle,
    /// Not in the page: what a case puts in the label's place.
    text: NodeHandle,
    field: NodeHandle,
    select: NodeHandle,
    surface: NodeHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Nothing,
    Search,
    Other,
    Editor,
    /// The field, select or surface in the row.
    InRow,
    Row,
}
use Owner::*;

type Change = fn(&Page);

/// What happens between the press and the release.
#[derive(Clone, Copy)]
enum During {
    Page(Change),
    Drag,
    Cancel,
}
use During::{Cancel, Drag, Page as Then};

fn mount() -> (RinchApp, Page, Rc<Cell<u32>>) {
    let changes: Rc<Cell<u32>> = Rc::default();
    let editor = crate::editor::create_editor();
    assert!(editor.load_html("<p>words</p>"));
    let surface = create_render_surface();
    let out: Rc<RefCell<Option<Page>>> = Rc::default();
    let (changes_in, out_in) = (changes.clone(), out.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 600px");
        let boxed = |scope: &mut RenderScope, tag: &str, width: u32| {
            let node = scope.create_element(tag);
            let style = format!("display: block; width: {width}px; height: 40px");
            node.set_attribute("style", &style);
            node
        };
        let search = boxed(scope, "input", 200);
        let changes = changes_in.clone();
        let onchange =
            register_input_handler(InputCallback::new(move |_| changes.set(changes.get() + 1)));
        search.set_attribute("data-onchange", &onchange.0.to_string());
        let other = boxed(scope, "input", 200);
        let ed = editor.mount(scope);
        ed.set_attribute("style", "width: 400px; height: 60px");
        let row = boxed(scope, "div", 300);
        row.set_attribute("draggable", "true");
        let label = boxed(scope, "div", 100);
        label.append_child(&scope.create_text("one"));
        row.append_child(&label);
        let text = boxed(scope, "div", 100);
        text.append_child(&scope.create_text("two"));
        let select = boxed(scope, "select", 100);
        let option = scope.create_element("option");
        option.append_child(&scope.create_text("a"));
        select.append_child(&option);
        let surface_node = boxed(scope, "div", 100);
        surface_node.set_attribute("data-render-surface", &surface.id().to_string());
        for node in [&search, &other, &ed, &row] {
            root.append_child(node);
        }
        *out_in.borrow_mut() = Some(Page {
            search,
            other,
            editor: ed,
            row,
            label,
            text,
            field: boxed(scope, "input", 100),
            select,
            surface: surface_node,
        });
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let page = out.borrow_mut().take().unwrap();
    (app, page, changes)
}

fn send(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, VP, 1.0);
}

fn button(app: &mut RinchApp, down: bool, (x, y): (f32, f32)) {
    let button = MouseButton::Left;
    send(
        app,
        if down {
            PlatformEvent::MouseDown { x, y, button }
        } else {
            PlatformEvent::MouseUp { x, y, button }
        },
    );
}

/// A frame: parked focus work, then layout.
fn frame(app: &mut RinchApp) {
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    send(app, PlatformEvent::AboutToWait);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
}

/// A point 10 px into `node`.
fn in_node(app: &RinchApp, node: &NodeHandle) -> (f32, f32) {
    let d = app.doc.as_ref().unwrap().borrow();
    let (x, y, _, _) = painted_element_box(&d.tree, node.node_id().0);
    (x + 10.0, y + 10.0)
}

fn owner(app: &RinchApp, page: &Page) -> Owner {
    let node = match app.focus_target {
        FocusTarget::None => return Nothing,
        FocusTarget::Surface(_) => return InRow,
        FocusTarget::Input(id)
        | FocusTarget::Editor(id)
        | FocusTarget::Select(id)
        | FocusTarget::Node(id) => id,
    };
    [
        (&page.search, Search),
        (&page.other, Other),
        (&page.editor, Editor),
        (&page.field, InRow),
        (&page.select, InRow),
        (&page.row, Row),
    ]
    .into_iter()
    .find_map(|(n, owner)| (n.node_id().0 == node).then_some(owner))
    .unwrap_or_else(|| panic!("{:?}", app.focus_target))
}

/// Whether CSS `:focus` is on the field or element that has the keyboard, if
/// one does. (An editor and a surface take no `:focus`.)
fn focus_style_agrees(app: &RinchApp) -> bool {
    let focused = app.doc.as_ref().unwrap().borrow();
    let focused = focused.tree.interaction.focused_node;
    match app.focus_target {
        FocusTarget::Input(id) | FocusTarget::Select(id) | FocusTarget::Node(id) => {
            focused == Some(id)
        }
        _ => true,
    }
}

struct Case {
    name: &'static str,
    setup: Change,
    onmousedown: Option<Change>,
    during: During,
    /// The owner at last with a mouse or a pen, and with a finger.
    want: (Owner, Owner),
}

/// The owner after `case` with `before` focused, how often `search` committed
/// the edit made in it, and [`focus_style_agrees`].
fn run(case: &Case, before: Owner, kind: SurfacePointerKind) -> ((Owner, u32), bool) {
    struct Unnamed;
    impl Drop for Unnamed {
        fn drop(&mut self) {
            set_current_pointer(None);
        }
    }
    let _unnamed = Unnamed;
    let (mut app, page, changes) = mount();
    (case.setup)(&page);
    if let Some(handler) = case.onmousedown {
        let p = page.clone();
        let id = register_handler(Rc::new(move || handler(&p)));
        page.row.set_attribute("data-onmousedown", &id.to_string());
    }
    frame(&mut app);
    let first = match before {
        Search => &page.search,
        _ => &page.editor,
    };
    let at = in_node(&app, first);
    button(&mut app, true, at);
    button(&mut app, false, at);
    assert_eq!(owner(&app, &page), before, "precondition");
    if before == Search {
        send(
            &mut app,
            PlatformEvent::KeyDown {
                key: KeyCode::KeyA,
                logical_key: None,
                text: Some("a".into()),
                modifiers: Modifiers::default(),
                repeat: KeyRepeat::Unknown,
            },
        );
    }

    set_current_pointer(Some(SurfacePointer {
        id: 7,
        kind,
        ..SurfacePointer::mouse(true)
    }));
    let at = in_node(&app, &page.row);
    button(&mut app, true, at);
    frame(&mut app);
    match case.during {
        Then(change) => change(&page),
        Drag => send(
            &mut app,
            PlatformEvent::MouseMove {
                x: at.0 + 40.0,
                y: at.1,
            },
        ),
        Cancel => send(&mut app, PlatformEvent::PointerCancel),
    }
    frame(&mut app);
    button(&mut app, false, at);
    frame(&mut app);
    (
        (owner(&app, &page), changes.get()),
        focus_style_agrees(&app),
    )
}

#[test]
fn the_keyboard_after_a_press_on_a_draggable_is_where_chrome_leaves_it() {
    fn case(name: &'static str, during: During, want: (Owner, Owner)) -> Case {
        Case {
            name,
            setup: |_| {},
            onmousedown: None,
            during,
            want,
        }
    }
    let still = Then(|_| {});
    let relabel: Change = |p| p.label.replace_with(&p.text);
    let rename: Change = |p| {
        p.label.replace_with(&p.field);
        p.field.focus();
    };
    let blurred = (Nothing, Nothing);
    let taken = (InRow, InRow);
    let shift: Change = |p| {
        let style = "display: block; width: 300px; height: 40px; margin-top: 15px";
        p.row.set_attribute("style", style);
    };
    let mut cases = vec![
        case("nothing", still, blurred),
        Case {
            onmousedown: Some(relabel),
            ..case("label replaced by onmousedown", still, blurred)
        },
        case("label replaced", Then(relabel), blurred),
        case("label removed", Then(|p| p.label.remove()), blurred),
        case("row moved", Then(shift), blurred),
        case(
            "a field in the label's place",
            Then(|p| p.label.replace_with(&p.field)),
            (Nothing, InRow),
        ),
        case("and focused", Then(rename), taken),
        Case {
            onmousedown: Some(rename),
            // Chrome's press blurs it again: rinch's own rule.
            ..case("and focused, by onmousedown", still, taken)
        },
        case(
            "another field focused",
            Then(|p| p.other.focus()),
            (Other, Nothing),
        ),
        case("a drag", Drag, (Nothing, Search)),
        case("a cancel", Cancel, (Nothing, Search)),
    ];
    let insides: [(&str, Change); 3] = [
        ("on a field", |p| p.label.replace_with(&p.field)),
        ("on a select", |p| p.label.replace_with(&p.select)),
        ("on a surface", |p| p.label.replace_with(&p.surface)),
    ];
    for (name, setup) in insides {
        cases.push(Case {
            setup,
            ..case(name, still, taken)
        });
        cases.push(Case {
            setup,
            ..case(name, Then(|p| p.other.focus()), (Other, InRow))
        });
    }
    for (name, during) in [("nofocus", still), ("nofocus, replaced", Then(relabel))] {
        cases.push(Case {
            setup: |p| p.row.set_attribute("data-nofocus", ""),
            ..case(name, during, (Search, Search))
        });
    }

    // A disabled `<select>` is an element that takes no focus: in a draggable,
    // in a plain box, in a focusable one and in a `data-nofocus` one. So is a
    // disabled text field (#3980).
    fn disabled_field(p: &Page) {
        p.field.set_attribute("disabled", "");
        p.label.replace_with(&p.field);
    }
    fn disabled_select(p: &Page) {
        p.select.set_attribute("disabled", "");
        p.label.replace_with(&p.select);
    }
    let disabled: [(&str, Change, (Owner, Owner)); 6] = [
        ("on a disabled select", disabled_select, blurred),
        (
            "on a disabled select, not draggable",
            |p| {
                disabled_select(p);
                p.row.remove_attribute("draggable");
            },
            blurred,
        ),
        (
            "on a disabled select, focusable row",
            |p| {
                disabled_select(p);
                p.row.set_attribute("tabindex", "0");
            },
            (Row, Row),
        ),
        (
            "on a disabled select, nofocus",
            |p| {
                disabled_select(p);
                p.row.set_attribute("data-nofocus", "");
            },
            (Search, Search),
        ),
        ("on a disabled field", disabled_field, blurred),
        (
            "on a disabled field, focusable row",
            |p| {
                disabled_field(p);
                p.row.set_attribute("tabindex", "0");
            },
            (Row, Row),
        ),
    ];
    for (name, setup, want) in disabled {
        cases.push(Case {
            setup,
            ..case(name, still, want)
        });
    }

    let mut wrong = Vec::new();
    for case in &cases {
        for before in [Search, Editor] {
            for (kind, want) in [
                (SurfacePointerKind::Mouse, case.want.0),
                (SurfacePointerKind::Pen, case.want.0),
                (SurfacePointerKind::Touch, case.want.1),
            ] {
                // `Search` in the table is what had the focus before.
                let want = if want == Search { before } else { want };
                let commits = u32::from(before == Search && want != Search);
                let (got, agrees) = run(case, before, kind);
                if got != (want, commits) {
                    wrong.push(format!(
                        "{}, {before:?} focused, {kind:?}: {got:?}, want {:?}",
                        case.name,
                        (want, commits)
                    ));
                }
                if !agrees {
                    wrong.push(format!(
                        "{}, {before:?} focused, {kind:?}: `:focus` is not where the keyboard is",
                        case.name
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The press moves the focus, not the release.
#[test]
fn a_mouse_press_on_a_draggable_blurs_at_once() {
    let (mut app, page, _) = mount();
    let at = in_node(&app, &page.search);
    button(&mut app, true, at);
    button(&mut app, false, at);
    let at = in_node(&app, &page.row);
    button(&mut app, true, at);
    assert_eq!(owner(&app, &page), Nothing);
    assert!(app.pending_drag.is_some());
}
