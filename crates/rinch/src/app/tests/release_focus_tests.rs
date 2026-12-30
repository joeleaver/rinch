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
use rinch_core::events::{
    InputCallback, ScrollEvent, register_handler, register_input_handler, register_scroll_handler,
};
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
    button: NodeHandle,
    area: NodeHandle,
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
        let area = boxed(scope, "textarea", 300);
        area.append_child(&scope.create_text(&"line\n".repeat(40)));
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
            button: boxed(scope, "button", 100),
            area,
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

fn type_a(app: &mut RinchApp) {
    let key = PlatformEvent::KeyDown {
        key: KeyCode::KeyA,
        logical_key: None,
        text: Some("a".into()),
        modifiers: Modifiers::default(),
        repeat: KeyRepeat::Unknown,
    };
    send(app, key);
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
        type_a(&mut app);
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

/// A press on a scrollbar is on its scroller, not on the content the bar is
/// painted over: the claim, `:focus`, the focus events and the commit all say
/// so, and the bar still scrolls. Chrome 159's answers for every button: a
/// scroller with nothing focusable around it leaves the focus where it was.
#[test]
fn a_press_on_a_scrollbar_focuses_as_its_scroller_does() {
    use rinch_dom::paint::scrollbar::{MARGIN, THICKNESS};
    const LEFT: MouseButton = MouseButton::Left;
    type Content = (&'static str, fn(&Page) -> NodeHandle, bool);
    // The content under the bar, and whether the scroller is focusable. The
    // text area is its own scroller, in the row's place.
    let rows: [Content; 10] = [
        ("button", |p| p.button.clone(), false),
        ("field", |p| p.field.clone(), false),
        ("select", |p| p.select.clone(), false),
        ("div", |p| p.label.clone(), false),
        ("button, focusable row", |p| p.button.clone(), true),
        ("field, focusable row", |p| p.field.clone(), true),
        ("select, focusable row", |p| p.select.clone(), true),
        ("nofocus, focusable row", |p| p.label.clone(), true),
        ("text area", |p| p.area.clone(), true),
        ("text area, scrolled", |p| p.area.clone(), true),
    ];
    let mut wrong = Vec::new();
    for ((name, content, takes), before) in rows
        .into_iter()
        .flat_map(|row| [Nothing, Search, Editor].map(|before| (row, before)))
    {
        for pressed in [LEFT, MouseButton::Right, MouseButton::Middle] {
            let (mut app, page, changes) = mount();
            let content = content(&page);
            let own_bar = name.starts_with("text area");
            // Scrolled away from its caret, which is at the start: the focus
            // must not bring it back under the pointer.
            let start = if name == "text area, scrolled" {
                200.0
            } else {
                0.0
            };
            page.row.remove_attribute("draggable");
            let scroller = if own_bar {
                page.row.replace_with(&content);
                let style = "display: block; width: 300px; height: 90px; overflow-y: auto";
                content.set_attribute("style", style);
                content.clone()
            } else {
                let style = "width: 300px; height: 90px; overflow-y: auto";
                page.row.set_attribute("style", style);
                content.set_attribute("style", "display: block; width: 100%; height: 400px");
                if name != "div" && !name.starts_with("nofocus") {
                    page.label.replace_with(&content);
                }
                if name.starts_with("nofocus") {
                    content.set_attribute("data-nofocus", "");
                }
                if takes {
                    page.row.set_attribute("tabindex", "0");
                }
                page.row.clone()
            };
            let log: Rc<RefCell<Vec<&str>>> = Rc::default();
            for (node, focus, blur) in [
                (&page.search, "search focus", "search blur"),
                (&scroller, "scroller focus", "scroller blur"),
                (&content, "content focus", "content blur"),
            ] {
                if own_bar && node.node_id() == content.node_id() && focus != "scroller focus" {
                    continue;
                }
                for (attr, entry) in [("data-onfocus", focus), ("data-onblur", blur)] {
                    let log = log.clone();
                    let id = register_handler(Rc::new(move || log.borrow_mut().push(entry)));
                    node.set_attribute(attr, &id.to_string());
                }
            }
            frame(&mut app);
            if before != Nothing {
                let first = if before == Search {
                    &page.search
                } else {
                    &page.editor
                };
                let at = in_node(&app, first);
                button(&mut app, true, at);
                button(&mut app, false, at);
            }
            if before == Search {
                type_a(&mut app);
            }
            let id = scroller.node_id().0;
            if start > 0.0 {
                let doc = app.doc.as_ref().unwrap();
                let mut d = doc.borrow_mut();
                d.tree.get_mut(id).unwrap().scroll_offset.1 = start;
                d.tree.mark_scrolled(id);
            }
            let scrolls = Rc::new(Cell::new(0));
            let count = scrolls.clone();
            let onscroll =
                register_scroll_handler((move |_: ScrollEvent| count.set(count.get() + 1)).into());
            scroller.set_attribute("data-onscroll", &onscroll.0.to_string());
            frame(&mut app);
            log.borrow_mut().clear();
            scrolls.set(0);
            let held = app.focus_target;

            let (x, y) = {
                let d = app.doc.as_ref().unwrap().borrow();
                let (x, y, w, _) = painted_element_box(&d.tree, id);
                let x = x + w - (MARGIN + THICKNESS / 2.0) as f32;
                // On the track, or on the thumb of the one scrolled away.
                let on_thumb = |&dy: &u32| {
                    super::hit_testing::find_scrollbar_hit(&d.tree, x, y + dy as f32)
                        .is_some_and(|bar| bar.track.thumb_contains(start, dy.into()))
                };
                let dy = match start > 0.0 {
                    true => 2 + (0..90).find(on_thumb).expect("a thumb"),
                    false => 30,
                };
                let at = (x, y + dy as f32);
                let bar = super::hit_testing::find_scrollbar_hit(&d.tree, at.0, at.1);
                assert_eq!(bar.map(|b| b.node_id), Some(id), "{name}: the bar");
                let under = hit_test(&d.tree, at.0, at.1);
                assert_eq!(under, Some(content.node_id().0), "{name}: under it");
                at
            };
            let button = pressed;
            send(&mut app, PlatformEvent::MouseDown { x, y, button });
            frame(&mut app);
            let offset = |app: &RinchApp| {
                let d = app.doc.as_ref().unwrap().borrow();
                d.tree.get(id).unwrap().scroll_offset.1
            };
            if start > 0.0 {
                let pressed = (offset(&app), scrolls.get(), app.scrollbar_drag.is_some());
                let want = (start, 0, button == LEFT);
                if pressed != want {
                    wrong.push(format!(
                        "{name}, {before:?}, {button:?}, pressed: {pressed:?}, want {want:?}"
                    ));
                }
            }
            send(&mut app, PlatformEvent::MouseMove { x, y: y + 20.0 });
            let scrolled = offset(&app) != start;
            let y = y + 20.0;
            send(&mut app, PlatformEvent::MouseUp { x, y, button });
            frame(&mut app);

            let claim = match (takes, own_bar) {
                (false, _) => held,
                (true, false) => FocusTarget::Node(id),
                (true, true) => FocusTarget::Input(id),
            };
            let style = match claim {
                FocusTarget::Input(id) | FocusTarget::Node(id) => Some(id),
                _ => None,
            };
            let mut events = Vec::new();
            if takes && before == Search {
                events.push("search blur");
            }
            if takes {
                events.push("scroller focus");
            }
            let commits = u32::from(takes && before == Search);
            let focused = {
                let d = app.doc.as_ref().unwrap().borrow();
                d.tree.interaction.focused_node
            };
            let got = (
                app.focus_target,
                focused,
                log.take(),
                changes.get(),
                scrolled,
            );
            let want = (claim, style, events, commits, pressed == LEFT);
            if got != want {
                wrong.push(format!(
                    "{name}, {before:?}, {pressed:?}: {got:?}, want {want:?}"
                ));
            }
            if start > 0.0 {
                // A key brings the caret back, which is on the first line.
                type_a(&mut app);
                if offset(&app) > 5.0 {
                    wrong.push(format!("{name}, {pressed:?}: typed at {}", offset(&app)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
