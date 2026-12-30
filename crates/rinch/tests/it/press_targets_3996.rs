//! What a press is on, as Chrome 159 answers it: a scrollbar's press and
//! release are its scroller's (#3996), a press on nothing focusable blurs
//! (#3996), and what `onmousedown` builds under the pointer can be dragged
//! (#3994).

use rinch::prelude::*;
use rinch::testing::TestApp;
use std::cell::RefCell;
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

/// A handler that logs `what`.
fn note(log: &Log, what: &'static str) -> impl Fn() + 'static {
    let log = log.clone();
    move || log.borrow_mut().push(what.into())
}

/// A point on `scroller`'s vertical bar, near its top: on the thumb.
fn on_bar(t: &TestApp, scroller: &str) -> (f32, f32) {
    let b = t.bounds(scroller);
    (b.x + b.width - 5.0, b.y + 8.0)
}

fn focused_id(t: &TestApp) -> Option<String> {
    t.focused().and_then(|n| n.get_attribute("id"))
}

/// Two nested scrollers over clickable content, and an element beside them.
/// With `gone`, pressing the inner one removes it.
fn scrollers(gone: bool) -> (TestApp, Log) {
    let log = Log::default();
    let l = log.clone();
    let t = TestApp::mount(move |__scope: &mut RenderScope| {
        let shown = Signal::new(true);
        let (outer_down, outer_up) = (note(&l, "outer down"), note(&l, "outer up"));
        let (beside_up, menu) = (note(&l, "beside up"), note(&l, "outer menu"));
        let (l, inner) = (l.clone(), l.clone());
        rsx! {
            div {
                div {
                    id: "outer",
                    style: "width: 300px; height: 200px; overflow-y: auto",
                    onmousedown: outer_down,
                    onmouseup: outer_up,
                    oncontextmenu: menu,
                    if shown.get() {
                        div {
                            id: "inner",
                            style: "width: 200px; height: 100px; overflow-y: auto",
                            onmousedown: {
                                let down = note(&inner, "inner down");
                                move || {
                                    down();
                                    if gone {
                                        shown.set(false);
                                    }
                                }
                            },
                            onmouseup: note(&inner, "inner up"),
                            div {
                                id: "content",
                                style: "height: 400px",
                                onmousedown: note(&inner, "content down"),
                                onmouseup: note(&inner, "content up"),
                                onclick: note(&inner, "content click"),
                            }
                        }
                    }
                    div {
                        style: "height: 600px",
                        onmousedown: note(&l, "filler down"),
                        onmouseup: note(&l, "filler up"),
                        onclick: note(&l, "filler click"),
                    }
                }
                div { id: "beside", style: "width: 300px; height: 100px", onmouseup: beside_up }
            }
        }
    });
    (t, log)
}

/// The press goes to the scroller whose bar it is on. So does the release of
/// its thumb, wherever the pointer is by then; another button's release goes to
/// what is under it.
#[test]
fn a_scrollbars_press_and_release_are_its_scrollers() {
    use MouseButton::{Left, Right};
    for (scroller, name) in [("#inner", "inner"), ("#outer", "outer")] {
        let (mut t, log) = scrollers(false);
        let (x, y) = on_bar(&t, scroller);
        let beside = t.center("#beside");
        t.mouse_down(x, y, Left);
        t.mouse_up(beside.0, beside.1, Left);
        assert!(t.handle(scroller).scroll_top() > 0.0, "{name}: it scrolls");
        assert_eq!(
            *log.borrow(),
            [format!("{name} down"), format!("{name} up")]
        );

        let (mut t, log) = scrollers(false);
        t.mouse_down(x, y, Right);
        t.mouse_up(x, y, Right);
        let want = [
            format!("{name} down"),
            "outer menu".into(),
            format!("{name} up"),
        ];
        assert_eq!(*log.borrow(), want);

        let (mut t, log) = scrollers(false);
        let content = t.bounds("#content");
        t.mouse_down(content.x + 20.0, content.y + 20.0, Left);
        t.mouse_up(x, y, Left);
        let up = format!("{name} up");
        assert_eq!(*log.borrow(), ["content down", "content click", &up]);
    }
}

/// `onmousedown` took the scroller away: the press is over. Nothing behind the
/// bar is clicked, focused or offered a menu, and the release is what is under
/// the pointer's.
#[test]
fn a_handler_that_removes_the_scroller_ends_its_bars_press() {
    for button in [MouseButton::Left, MouseButton::Right] {
        let (mut t, log) = scrollers(true);
        let (x, y) = on_bar(&t, "#inner");
        t.mouse_down(x, y, button);
        t.mouse_move(x, y + 30.0);
        t.mouse_up(x, y + 30.0, button);
        assert_eq!(*log.borrow(), ["inner down", "filler up"], "{button:?}");
        assert_eq!(t.handle("#outer").scroll_top(), 0.0, "{button:?}");
    }
}

/// A press on nothing focusable blurs what had the focus and gives nothing
/// `:focus`; Tab goes on from what was pressed. A press in
/// a focusable element focuses that one, and a `data-nofocus` one moves nothing.
#[test]
fn a_press_on_a_plain_element_blurs_and_tab_goes_on_from_it() {
    use MouseButton::{Left, Middle, Right};
    // What is pressed, what has the focus then, and where Tab goes.
    let rows = [
        ("#plain", None, "b"),
        ("#disabled", None, "b"),
        ("#label", None, "b"),
        ("#inside", Some("card"), "c"),
        ("#nofocus", Some("a"), "b"),
        ("#in-editable", Some("editable"), "b"),
    ];
    for (press, focus, next) in rows {
        for button in [Left, Right, Middle] {
            let mut t = TestApp::mount(|__scope: &mut RenderScope| {
                rsx! {
                    div {
                        input { id: "a" }
                        div { id: "plain", style: "height: 20px" }
                        button { id: "disabled", disabled: true, "off" }
                        label { id: "label", style: "display: block; height: 20px", "a label" }
                        div { contenteditable: "true", id: "editable",
                            div { id: "in-editable", style: "height: 20px", "words" }
                        }
                        div { id: "nofocus", data-nofocus: "", style: "height: 20px" }
                        button { id: "b", "b" }
                        div { id: "card", tabindex: "0",
                            div { id: "inside", style: "height: 20px" }
                        }
                        button { id: "c", "c" }
                    }
                }
            });
            t.focus("#a");
            t.press(press, button);
            let case = format!("{press}, {button:?}");
            assert_eq!(focused_id(&t).as_deref(), focus, "{case}: the focus");
            let styled = t.query(":focus").and_then(|n| n.get_attribute("id"));
            assert_eq!(styled.as_deref(), focus, "{case}: `:focus`");
            t.release(press, button);
            t.press_key("Tab");
            assert_eq!(focused_id(&t).as_deref(), Some(next), "{case}: Tab");
        }
    }
}

/// A draggable that `onmousedown` puts in place of a plain element is dragged
/// by the same press; the click of a press that does not move is made once.
#[test]
fn a_draggable_built_by_the_press_is_dragged_by_it() {
    for moves in [true, false] {
        let log = Log::default();
        let l = log.clone();
        let mut t = TestApp::mount(move |__scope: &mut RenderScope| {
            let armed = Signal::new(false);
            let (click, l) = (note(&l, "click"), l.clone());
            rsx! {
                div { id: "row", style: "width: 200px; height: 40px", onclick: click,
                    if armed.get() {
                        div {
                            id: "new",
                            style: "height: 40px",
                            draggable: "true",
                            ondragstart: note(&l, "dragstart"),
                            ondragend: note(&l, "dragend"),
                        }
                    } else {
                        div { id: "old", style: "height: 40px", onmousedown: move || armed.set(true) }
                    }
                }
            }
        });
        let (x, y) = t.center("#row");
        t.mouse_down(x, y, MouseButton::Left);
        if moves {
            t.mouse_move(x + 20.0, y);
            t.mouse_move(x + 30.0, y);
        }
        t.mouse_up(x + if moves { 30.0 } else { 0.0 }, y, MouseButton::Left);
        // The press is over: moving on drags nothing.
        t.mouse_move(x + 60.0, y);
        let drag: &[&str] = if moves {
            &["dragstart", "dragend"]
        } else {
            &[]
        };
        let got = log.borrow();
        let drags: Vec<_> = got.iter().filter(|e| *e != "click").collect();
        assert_eq!(drags, drag, "moves: {moves}");
        assert!(got.len() - drags.len() <= 1, "one click at most: {got:?}");
    }
}
