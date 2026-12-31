//! A panic in an app's callback does not break the rest of the page (#4004): what the
//! cut call left held is put back once nothing is on the stack
//! (`rinch_core::leftovers`). One test per kind of state; the editor's are in
//! `editor/editor_panic_leftovers_4004.rs`.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- document::panic_leftovers_4004::
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::page_frame::page_test;
use crate::support::cut::cut;
use crate::support::turn::next_task;
use rinch::prelude::*;
use rinch::render_surface::{RenderSurface, SurfaceWriter, create_render_surface};
use rinch_core::element::ThemeProviderProps;
use rinch_core::reactive::{Effect, PollRate, poll_signal};
use wasm_bindgen::JsCast;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// A mounted root. Dropped, it is gone: the tests of this module share a page.
struct Mounted {
    root: rinch_web::RootHandle,
    host: web_sys::Element,
}

impl Drop for Mounted {
    fn drop(&mut self) {
        self.root.unmount();
        self.host.remove();
    }
}

#[must_use]
fn mount(build: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) -> Mounted {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), build);
    Mounted { root, host }
}

fn click(on: &Mounted, selector: &str) {
    let el = on.host.query_selector(selector).unwrap().expect(selector);
    el.unchecked_into::<web_sys::HtmlElement>().click();
}

/// Tasks until `done`, for at most about two seconds.
async fn until(what: &str, done: impl Fn() -> bool) {
    let clock = web_sys::window().unwrap().performance().unwrap();
    let end = clock.now() + 2000.0;
    while !done() {
        assert!(clock.now() < end, "{what}");
        next_task().await;
    }
}

/// The open batch and the button's gesture. What the handler wrote before it panicked
/// shows at once, without another event.
#[page_test]
async fn a_click_handler_that_panics_leaves_the_page_and_its_button_working() {
    let n = Signal::new(0);
    let on = mount(move |__scope| {
        rsx! {
            div {
                p { {|| n.get().to_string()} }
                button {
                    onclick: move || {
                        n.update(|n| *n += 1);
                        assert!(n.get() > 1, "the first click fails");
                    },
                    "Add"
                }
            }
        }
    });
    let shown = || on.host.query_selector("p").unwrap().unwrap().text_content();
    assert_eq!(shown().as_deref(), Some("0"));
    click(&on, "button");
    next_task().await;
    assert_eq!(shown().as_deref(), Some("1"));
    click(&on, "button");
    assert_eq!(
        shown().as_deref(),
        Some("2"),
        "the same button, in its event"
    );
}

/// A handler that dispatches an event itself is not taken for a leftover when a
/// listener of that event panics: its batch stays one batch until it returns.
#[page_test]
async fn a_panic_in_a_nested_event_ends_nothing_of_the_handler_around_it() {
    let (a, b) = (Signal::new(0), Signal::new(0));
    let seen: Rc<RefCell<Vec<(i32, i32)>>> = Rc::default();
    let log = seen.clone();
    let on = mount(move |__scope| {
        Effect::new(move || log.borrow_mut().push((a.get(), b.get())));
        rsx! {
            button {
                onclick: move || {
                    a.set(1);
                    cut(|| panic!("in the event inside"));
                    b.set(1);
                },
                "Both"
            }
        }
    });
    click(&on, "button");
    next_task().await;
    assert_eq!(*seen.borrow(), [(0, 0), (1, 1)]);
}

/// The running effect, as the current observer and as a borrowed body.
#[page_test]
async fn an_effect_that_panics_runs_again_and_observes_nothing_meanwhile() {
    rinch_web::install_runtime();
    let (s, unread) = (Signal::new(0), Signal::new(0));
    let runs = Rc::new(Cell::new(0));
    let count = runs.clone();
    let body = move || {
        count.set(count.get() + 1);
        assert!(s.get() != 1, "one is refused");
    };
    let _effect = Effect::new(body);
    cut(move || s.set(1));
    assert_eq!(runs.get(), 2);
    next_task().await;
    unread.get();
    unread.set(1);
    assert_eq!(runs.get(), 2, "a read after the panic is not the effect's");
    s.set(2);
    assert_eq!(runs.get(), 3);
}

/// An effect that panics each time it runs is tried once more at most: the recovery
/// does not go round.
#[page_test]
async fn an_effect_that_always_panics_does_not_keep_the_page_busy() {
    rinch_web::install_runtime();
    let s = Signal::new(0);
    let runs = Rc::new(Cell::new(0));
    let count = runs.clone();
    let body = move || {
        count.set(count.get() + 1);
        assert_eq!(s.get(), 0);
    };
    let _effect = Effect::new(body);
    cut(move || {
        rinch_core::batch(|| {
            s.set(1);
            panic!("before the effect ran");
        })
    });
    for _ in 0..5 {
        next_task().await;
    }
    assert_eq!(runs.get(), 2, "the first run, and one from the recovery");
}

/// A value being read is usable again; one being changed may be half changed, and is
/// not handed out.
#[page_test]
async fn a_signal_cut_in_a_read_is_usable_and_one_cut_in_a_change_is_not() {
    rinch_web::install_runtime();
    let (read, changed) = (Signal::new(1), Signal::new(1));
    cut(move || read.with(|_| panic!("in with")));
    cut(move || changed.update(|_| panic!("in update")));
    next_task().await;
    read.set(2);
    assert_eq!(read.get(), 2);
    let got = Rc::new(Cell::new(None));
    let out = got.clone();
    cut(move || out.set(Some(changed.get())));
    assert_eq!(got.get(), None);
}

/// A cached value whose `clone` panicked can be computed again.
#[page_test]
async fn a_memo_cut_while_it_was_read_can_be_read_again() {
    #[derive(PartialEq)]
    struct Fussy(i32);
    impl Clone for Fussy {
        fn clone(&self) -> Self {
            assert!(self.0 != 1, "one is not cloned");
            Fussy(self.0)
        }
    }
    rinch_web::install_runtime();
    let s = Signal::new(1);
    let memo = rinch_core::Memo::new(move || Fussy(s.get()));
    cut(move || {
        memo.get();
    });
    next_task().await;
    s.set(2);
    assert_eq!(memo.get().0, 2);
}

/// A context whose `clone` panicked, and every other one.
#[page_test]
async fn a_context_cut_while_it_was_cloned_leaves_the_contexts_working() {
    struct Once(Rc<Cell<u32>>);
    impl Clone for Once {
        fn clone(&self) -> Self {
            self.0.set(self.0.get() + 1);
            assert!(self.0.get() != 2, "the first use fails");
            Once(self.0.clone())
        }
    }
    rinch_web::install_runtime();
    rinch_core::create_context(Once(Rc::default()));
    cut(|| {
        rinch_core::use_context::<Once>();
    });
    next_task().await;
    rinch_core::create_context(7_u8);
    assert_eq!(rinch_core::use_context::<u8>(), 7);
    assert_eq!(rinch_core::use_context::<Once>().0.get(), 3);
}

/// The "an observer is running" mark.
#[page_test]
async fn a_child_observer_that_panics_does_not_silence_the_others() {
    let nodes: Rc<RefCell<Vec<NodeHandle>>> = Rc::default();
    let out = nodes.clone();
    let _on = mount(move |__scope| {
        let list: NodeHandle = rsx! { div {} };
        *out.borrow_mut() = vec![rsx! { p {} }, rsx! { p {} }, list.clone()];
        list
    });
    let list = nodes.borrow_mut().pop().unwrap();
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    rinch_core::dom::on_child_inserted(&list, move |_| {
        count.set(count.get() + 1);
        assert!(count.get() > 1, "the first child fails");
    });
    let (parent, child) = (list.clone(), nodes.borrow_mut().pop().unwrap());
    cut(move || parent.append_child(&child));
    next_task().await;
    list.append_child(&nodes.borrow_mut().pop().unwrap());
    assert_eq!(calls.get(), 2);
}

/// The "from the keyboard" mark of a `contextmenu` being dispatched.
#[page_test]
async fn a_context_menu_handler_that_panics_does_not_leave_the_keyboard_mark() {
    let heard = Rc::new(Cell::new(false));
    let out = heard.clone();
    let on = mount(move |__scope| {
        rsx! {
            div {
                oncontextmenu: move || {
                    out.set(rinch_core::events::context_menu_from_keyboard());
                    panic!("no menu");
                },
                "Area"
            }
        }
    });
    let area = on
        .host
        .query_selector("[data-oncontextmenu]")
        .unwrap()
        .unwrap();
    // The menu key's press, and then its event, which has no button.
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key("ContextMenu");
    init.set_code("ContextMenu");
    let key = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    area.dispatch_event(&key).unwrap();
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_button(-1);
    let menu = web_sys::MouseEvent::new_with_mouse_event_init_dict("contextmenu", &init).unwrap();
    area.dispatch_event(&menu).unwrap();
    assert!(heard.get(), "the handler ran, for the keyboard");
    next_task().await;
    assert!(!rinch_core::events::context_menu_from_keyboard());
}

/// The "being built" mark: a key outside every root is the mounted root's again, not
/// the one's whose build failed.
#[page_test]
async fn a_build_that_panics_does_not_take_the_other_roots_keys() {
    let keys = Rc::new(Cell::new(0));
    let count = keys.clone();
    let _on = mount(move |__scope| {
        rinch_core::set_keyboard_interceptor(move |_| {
            count.set(count.get() + 1);
            false
        });
        rsx! { div {} }
    });
    let press = || {
        let init = web_sys::KeyboardEventInit::new();
        init.set_bubbles(true);
        init.set_key("a");
        let key =
            web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
        document().body().unwrap().dispatch_event(&key).unwrap();
    };
    press();
    assert_eq!(keys.get(), 1);
    cut(|| {
        let _never = mount(|_| panic!("in the build"));
    });
    next_task().await;
    press();
    assert_eq!(keys.get(), 2);
    assert!(
        rinch_core::reactive::current_owner().is_none(),
        "nothing of the failed build owns what is made now"
    );
}

/// The queue of polls being drained, and the drain's next turn.
#[page_test]
async fn a_poll_that_panics_does_not_stop_the_others() {
    let (source, bad) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
    let polled: Rc<Cell<Option<Signal<i32>>>> = Rc::default();
    let (from, fail, out) = (source.clone(), bad.clone(), polled.clone());
    let _on = mount(move |__scope| {
        let failing = move || assert!(!fail.replace(false), "one sample fails");
        poll_signal(failing, PollRate::EveryFrame);
        out.set(Some(poll_signal(move || from.get(), PollRate::EveryFrame)));
        rsx! { div {} }
    });
    let polled = polled.get().unwrap();
    source.set(1);
    until("polls run", || polled.get() == 1).await;
    bad.set(true);
    until("the bad sample was taken", || !bad.get()).await;
    source.set(2);
    until("polls go on", || polled.get() == 2).await;
    bad.set(true);
    until("and so does the one that failed", || !bad.get()).await;
}

/// The table's "being polled" entry.
#[page_test]
async fn a_task_that_panics_is_finished() {
    rinch_web::install_runtime();
    let task = rinch_core::spawn_local(async { panic!("in a task") });
    assert!(!task.is_finished());
    until("the task has ended", || task.is_finished()).await;
}

/// The borrows of the frame loop: the surface draws again when asked, and another
/// surface can be made.
#[page_test]
async fn a_render_callback_that_panics_can_be_asked_for_another_frame() {
    let surface = create_render_surface();
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let draw = move |writer: &SurfaceWriter, w: u32, h: u32| {
        count.set(count.get() + 1);
        assert!(count.get() > 1, "the first frame fails");
        writer.submit_frame(&vec![255; (w * h * 4) as usize], w, h);
    };
    surface.set_render_callback(draw);
    let mounted = surface.clone();
    let _on = mount(move |__scope| {
        rsx! {
            div { style: "width: 60px; height: 40px;",
                RenderSurface { surface: Some(mounted.clone()) }
            }
        }
    });
    until("the first frame", || calls.get() == 1).await;
    next_task().await;
    create_render_surface();
    surface.request_frame();
    until("a frame after the panic", || calls.get() > 1).await;
}
