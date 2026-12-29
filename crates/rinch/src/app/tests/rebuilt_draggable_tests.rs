//! What a drag drags when the press that began it changed the page: it blurred
//! a field, whose `onchange` rebuilt, removed or moved the draggable pressed.
//!
//! Every answer is Chrome 159's, measured with a real mouse: the draggable at
//! the press point when the drag starts, on the page laid out as it is then.

use super::*;
use rinch_core::events::{InputCallback, register_input_handler};
use std::cell::RefCell;

const VP: (u32, u32) = (800, 600);

type Log = Rc<RefCell<Vec<String>>>;

/// ```text
/// field (its onchange runs a row's change)
/// column
///   spacer (0 high)
///   above (draggable, clickable)
///   card (draggable, clickable)
/// ```
#[derive(Clone)]
struct Board {
    field: NodeHandle,
    column: NodeHandle,
    spacer: NodeHandle,
    card: NodeHandle,
    /// What a row puts in the card's place.
    fresh: NodeHandle,
}

type Change = fn(&Board);

fn mount(tag: &'static str, change: Change) -> (RinchApp, Board, Log) {
    let log: Log = Rc::default();
    let out: Rc<RefCell<Option<Board>>> = Rc::default();
    let (log_in, out_in) = (log.clone(), out.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let boxed = |scope: &mut RenderScope, tag: &str, name: &'static str, height: u32| {
            let node = scope.create_element(tag);
            let style = format!(
                "display: block; box-sizing: border-box; padding: 0; border: 0; \
                 width: 200px; height: {height}px"
            );
            node.set_attribute("style", &style);
            for (attr, what) in [("data-rid", "click"), ("data-ondragstart", "drag")] {
                let log = log_in.clone();
                let id =
                    scope.register_handler(move || log.borrow_mut().push(format!("{what} {name}")));
                node.set_attribute(attr, &id.0.to_string());
            }
            node
        };
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 600px");
        let field = scope.create_element("input");
        field.set_attribute("style", "display: block; width: 200px; height: 40px");
        let column = boxed(scope, "div", "column", 300);
        let spacer = boxed(scope, "div", "spacer", 0);
        let above = boxed(scope, "div", "above", 40);
        let card = boxed(scope, tag, "card", 40);
        let fresh = boxed(scope, tag, "fresh", 40);
        for node in [&above, &card, &fresh] {
            node.set_attribute("draggable", "true");
        }
        for node in [&spacer, &above, &card] {
            column.append_child(node);
        }
        root.append_child(&field);
        root.append_child(&column);
        let board = Board {
            field,
            column,
            spacer,
            card,
            fresh,
        };
        let b = board.clone();
        let onchange = register_input_handler(InputCallback::new(move |_| change(&b)));
        board
            .field
            .set_attribute("data-onchange", &onchange.0.to_string());
        *out_in.borrow_mut() = Some(board);
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    let board = out.borrow_mut().take().unwrap();
    (app, board, log)
}

fn send(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, VP, 1.0);
}

fn frame(app: &mut RinchApp) {
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
}

/// Edit the field, then press the card 10 px in, move 20 px and release.
/// `frames`: a frame is drawn after the press, as it usually is.
fn drag_card(tag: &'static str, draggable_column: bool, change: Change, frames: bool) -> String {
    let (mut app, board, log) = mount(tag, change);
    if draggable_column {
        board.column.set_attribute("draggable", "true");
    }
    frame(&mut app);
    let corner = |app: &RinchApp, node: &NodeHandle| {
        let d = app.doc.as_ref().unwrap().borrow();
        let (x, y, _, _) = painted_element_box(&d.tree, node.node_id().0);
        (x + 10.0, y + 10.0)
    };
    let button = MouseButton::Left;
    let (x, y) = corner(&app, &board.field);
    send(&mut app, PlatformEvent::MouseDown { x, y, button });
    send(&mut app, PlatformEvent::MouseUp { x, y, button });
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
    frame(&mut app);

    let (x, y) = corner(&app, &board.card);
    send(&mut app, PlatformEvent::MouseDown { x, y, button });
    if frames {
        frame(&mut app);
    }
    for dx in [2.0, 20.0] {
        send(&mut app, PlatformEvent::MouseMove { x: x + dx, y });
    }
    if let Some(drag) = &app.active_dnd {
        // The grabbed point of what is dragged stays under the pointer.
        let d = app.doc.as_ref().unwrap().borrow();
        let (left, top, _, _) = painted_element_box(&d.tree, drag.node_id);
        assert_eq!(drag.anchor, (x - left, y - top));
    }
    let x = x + 20.0;
    send(&mut app, PlatformEvent::MouseUp { x, y, button });
    assert!(app.active_dnd.is_none() && app.pending_drag.is_none());
    let log = log.borrow();
    log.join(", ")
}

#[test]
fn a_drag_takes_the_draggable_at_the_press_point_when_it_starts() {
    // The change, and what happens in a plain and in a draggable column.
    let rows: [(&str, Change, &str, &str); 6] = [
        ("nothing", |_| {}, "drag card", "drag card"),
        (
            "rebuilt",
            |b| b.card.replace_with(&b.fresh),
            "drag fresh",
            "drag fresh",
        ),
        ("removed", |b| b.card.remove(), "", "drag column"),
        (
            "no longer draggable",
            |b| b.card.set_attribute("draggable", "false"),
            "click card",
            "drag column",
        ),
        (
            "disabled",
            |b| b.card.set_attribute("disabled", ""),
            "drag card",
            "drag card",
        ),
        (
            "pushed down",
            |b| b.spacer.set_style("height", "40px"),
            "drag above",
            "drag above",
        ),
    ];
    let mut wrong = Vec::new();
    for (name, change, plain, column) in rows {
        // A `<div>` card leaves the blur to the click path; a `<button>`,
        // which takes the focus itself, commits the field before that.
        for tag in ["div", "button"] {
            for (draggable_column, want) in [(false, plain), (true, column)] {
                for frames in [false, true] {
                    let got = drag_card(tag, draggable_column, change, frames);
                    if got != want {
                        wrong.push(format!(
                            "{name}, <{tag}>, draggable column {draggable_column}, \
                             frames {frames}: {got:?}, Chrome {want:?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
