//! #3341: `ondblclick` on the desktop. The second press of a double click arms
//! it and that press's release fires it, after the two `click`s, at the
//! nearest element holding both the pressed and the released element, walking
//! up to the nearest live handler as `onclick` does. Driven through
//! `rinch::testing` on its virtual clock.

use rinch::prelude::*;
use rinch::testing::TestApp;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

type Log = Rc<RefCell<Vec<&'static str>>>;

/// Two 100x40 rows in a 200 px wide list:
/// - `#outer` has `onclick` and `ondblclick`, and holds `#inner` (no handler
///   of its own) and `#own`, whose own `ondblclick` is nearer;
/// - `#other`, beside them in `#list`, has neither.
///
/// `#list` has `ondblclick` too, so a double click whose press and release
/// are in different rows lands there.
fn mount() -> (TestApp, Log) {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let t = TestApp::mount(move |__scope: &mut RenderScope| {
        let push = move |what: &'static str| {
            let l = l.clone();
            move || l.borrow_mut().push(what)
        };
        let (click, dbl, own, list) = (
            push("click"),
            push("dblclick"),
            push("own dblclick"),
            push("list dblclick"),
        );
        rsx! {
            div { id: "list", style: "width: 200px", ondblclick: list,
                div { id: "outer", style: "height: 80px",
                    onclick: click,
                    ondblclick: dbl,
                    div { id: "inner", style: "height: 40px" }
                    div { id: "own", style: "height: 40px", ondblclick: own }
                }
                div { id: "other", style: "height: 40px" }
            }
        }
    });
    (t, log)
}

fn taken(log: &Log) -> Vec<&'static str> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn a_double_click_is_two_clicks_then_one_dblclick() {
    let (mut t, log) = mount();
    t.double_click_on("#inner");
    assert_eq!(taken(&log), ["click", "click", "dblclick"]);
}

#[test]
fn the_dblclick_runs_on_the_second_release_not_the_press() {
    let (mut t, log) = mount();
    t.click_on("#inner");
    t.press("#inner", MouseButton::Left);
    assert_eq!(taken(&log), ["click", "click"]);
    t.release("#inner", MouseButton::Left);
    assert_eq!(taken(&log), ["dblclick"]);
}

#[test]
fn the_nearest_handler_takes_it_and_no_ancestor_hears_it_again() {
    let (mut t, log) = mount();
    t.double_click_on("#own");
    assert_eq!(taken(&log), ["click", "click", "own dblclick"]);
}

#[test]
fn two_clicks_further_apart_than_the_double_click_time_are_not_one() {
    let (mut t, log) = mount();
    t.click_on("#inner");
    t.advance_time(Duration::from_millis(600));
    t.click_on("#inner");
    assert_eq!(taken(&log), ["click", "click"]);
}

#[test]
fn a_triple_click_fires_one_dblclick() {
    let (mut t, log) = mount();
    t.double_click_on("#inner");
    t.click_on("#inner");
    assert_eq!(taken(&log), ["click", "click", "dblclick", "click"]);
}

#[test]
fn a_release_in_another_element_fires_at_the_common_ancestor() {
    let (mut t, log) = mount();
    // The press counts by where it is: the release may be anywhere.
    t.click_on("#inner");
    t.press("#inner", MouseButton::Left);
    t.release("#other", MouseButton::Left);
    assert_eq!(taken(&log), ["click", "click", "list dblclick"]);
    // Released on `#own`, whose own handler is not the common ancestor's:
    // `#outer` holds both, so `#outer`'s runs and `#own`'s does not.
    t.advance_time(Duration::from_millis(600));
    t.click_on("#inner");
    t.press("#inner", MouseButton::Left);
    t.release("#own", MouseButton::Left);
    assert_eq!(taken(&log), ["click", "click", "dblclick"]);
}

#[test]
fn a_right_double_click_is_no_dblclick() {
    let (mut t, log) = mount();
    let c = t.center("#inner");
    for _ in 0..2 {
        t.right_click(c.0, c.1);
    }
    assert!(!taken(&log).contains(&"dblclick"));
}

/// A press that becomes an element drag is no click, and so no double click.
#[test]
fn a_second_press_that_drags_fires_no_dblclick() {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let mut t = TestApp::mount(move |__scope: &mut RenderScope| {
        let l = l.clone();
        rsx! {
            div { style: "width: 300px",
                div { id: "card", draggable: "true", style: "width: 100px; height: 40px",
                    ondblclick: move || l.borrow_mut().push("dblclick"),
                }
            }
        }
    });
    let (x, y) = t.center("#card");
    t.click(x, y);
    t.mouse_down(x, y, MouseButton::Left);
    // Out and back: the release is over the card, so only the drag tells
    // this press from a click.
    t.mouse_move(x + 60.0, y);
    t.mouse_move(x, y);
    t.mouse_up(x, y, MouseButton::Left);
    assert!(taken(&log).is_empty());

    // A draggable whose drag never started clicks on the release, and the
    // double click follows that click.
    t.advance_time(Duration::from_millis(600));
    t.double_click(x, y);
    assert_eq!(taken(&log), ["dblclick"]);
}

/// The second click's handler removes the element it pressed: the element
/// under the release stands for it, so the row's double click still lands.
#[test]
fn a_pressed_element_the_click_removed_leaves_the_release_target() {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let mut t = TestApp::mount(move |__scope: &mut RenderScope| {
        let clicks = Signal::new(0);
        let l = l.clone();
        rsx! {
            div { id: "row", style: "width: 200px; height: 40px",
                ondblclick: move || l.borrow_mut().push("row dblclick"),
                if clicks.get() < 2 {
                    div { id: "badge", style: "height: 40px",
                        onclick: move || clicks.update(|n| *n += 1),
                    }
                }
            }
        }
    });
    t.double_click_on("#badge");
    assert!(t.query("#badge").is_none(), "the second click removed it");
    assert_eq!(taken(&log), ["row dblclick"]);
}

/// The second click's handler **detaches** the element it pressed, keeping the
/// node alive (a captured handle's branch): it shares no ancestor with the
/// release any more, and the released element still stands for it.
#[test]
fn a_pressed_element_the_click_detached_leaves_the_release_target() {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let mut t = TestApp::mount(move |__scope: &mut RenderScope| {
        let clicks = Signal::new(0);
        let l = l.clone();
        let badge = rsx! {
            div { id: "badge", style: "height: 40px",
                onclick: move || clicks.update(|n| *n += 1),
            }
        };
        rsx! {
            div { id: "row", style: "width: 200px; height: 40px",
                ondblclick: move || l.borrow_mut().push("row dblclick"),
                if clicks.get() < 2 {
                    {badge.clone()}
                }
            }
        }
    });
    t.double_click_on("#badge");
    assert!(t.query("#badge").is_none(), "the second click detached it");
    assert_eq!(taken(&log), ["row dblclick"]);
}

/// Another button's press ends a left run, as Chrome counts per button.
#[test]
fn a_right_press_between_two_left_clicks_breaks_the_double_click() {
    let (mut t, log) = mount();
    let c = t.center("#inner");
    t.click(c.0, c.1);
    t.right_click(c.0, c.1);
    t.click(c.0, c.1);
    assert_eq!(taken(&log), ["click", "click"]);
}

// #3362: another button pressed while the second left press is still held
// disarms the double click, as in Chrome 159 (measured: no `dblclick` on the
// left release for a right or middle press, released before the left one or
// still held, over the same element or another). Firefox 162 fires it, as it
// counts each button apart; rinch's desktop follows Chrome, whose per-button
// run it already keeps. The left press's own `click` ran on the press.

/// Left click, then a left press on `#inner` with `between` done while it is
/// held, then the left release; returns what was heard after the first click.
fn second_press_with(between: impl FnOnce(&mut TestApp)) -> Vec<&'static str> {
    let (mut t, log) = mount();
    t.click_on("#inner");
    t.press("#inner", MouseButton::Left);
    assert_eq!(
        taken(&log),
        ["click", "click"],
        "both clicks run on the presses"
    );
    between(&mut t);
    t.release("#inner", MouseButton::Left);
    taken(&log)
}

#[test]
fn a_right_press_during_the_second_left_press_cancels_the_dblclick() {
    let heard = second_press_with(|t| {
        t.press("#inner", MouseButton::Right);
        t.release("#inner", MouseButton::Right);
    });
    assert_eq!(heard, Vec::<&str>::new());
}

#[test]
fn a_right_press_still_held_at_the_left_release_cancels_the_dblclick() {
    let (mut t, log) = mount();
    t.click_on("#inner");
    t.press("#inner", MouseButton::Left);
    t.press("#inner", MouseButton::Right);
    t.release("#inner", MouseButton::Left);
    t.release("#inner", MouseButton::Right);
    assert_eq!(taken(&log), ["click", "click"]);
}

#[test]
fn a_middle_press_during_the_second_left_press_cancels_the_dblclick() {
    let heard = second_press_with(|t| {
        t.press("#inner", MouseButton::Middle);
        t.release("#inner", MouseButton::Middle);
    });
    assert_eq!(heard, Vec::<&str>::new());
}

#[test]
fn a_right_press_on_another_element_cancels_the_dblclick() {
    let heard = second_press_with(|t| {
        t.press("#other", MouseButton::Right);
        t.release("#other", MouseButton::Right);
    });
    assert_eq!(heard, Vec::<&str>::new());
}

/// The cancelled run is over: the next two left clicks are a double click of
/// their own, with nothing carried over from it.
#[test]
fn after_a_cancelled_double_click_a_new_one_starts_fresh() {
    let (mut t, log) = mount();
    t.click_on("#inner");
    t.press("#inner", MouseButton::Left);
    t.press("#inner", MouseButton::Right);
    t.release("#inner", MouseButton::Right);
    t.release("#inner", MouseButton::Left);
    taken(&log);
    t.click_on("#inner");
    assert_eq!(taken(&log), ["click"], "a lone click, not the run's third");
    t.click_on("#inner");
    assert_eq!(taken(&log), ["click", "dblclick"]);
}
