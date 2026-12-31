//! What a panic cut in the middle of a change is neither used again nor dropped
//! (#4004, `rinch_core::leftovers`): a `sort_by` cut in its comparison holds an element
//! twice, and safe code must not get to free it twice.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- document::panic_memory_4004::
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::page_frame::page_test;
use crate::support::cut::{Items, cut};
use crate::support::turn::next_task;
use rinch::prelude::*;
use rinch::render_surface::{RenderSurface, create_render_surface};
use rinch_core::element::ThemeProviderProps;
use rinch_core::reactive::{Effect, PollRate, Scope, poll_signal};

const NONE: [u32; 8] = [0; 8];

/// The effect owns the items and changes them itself.
#[page_test]
async fn an_effect_cut_while_it_changed_what_it_owns_has_ended() {
    start();
    for at in Items::CUTS {
        let (mut items, drops) = Items::new();
        let s = Signal::new(0);
        let runs = Rc::new(Cell::new(0));
        let count = runs.clone();
        let scope = Scope::new();
        scope.run(|| {
            Effect::new(move || {
                count.set(count.get() + 1);
                if s.get() == 1 {
                    items.sort(at);
                }
            });
        });
        cut(move || s.set(1));
        next_task().await;
        s.set(2);
        assert_eq!(runs.get(), 2, "cut {at}");
        scope.dispose();
        assert_eq!(*drops.borrow(), NONE, "cut {at}");
    }
}

/// The same items in a cell: the effect is an `Fn`, so it runs again, and the cell
/// guards them. Disposing it drops neither.
#[page_test]
async fn an_effect_with_its_state_in_a_cell_runs_again_and_the_cell_stays_shut() {
    start();
    for at in Items::CUTS {
        let (items, drops) = Items::new();
        let items = RefCell::new(items);
        let s = Signal::new(0);
        let shut = Rc::new(Cell::new(None));
        let out = shut.clone();
        let scope = Scope::new();
        scope.run(|| {
            let body = move || match s.get() {
                0 => {}
                1 => items.borrow_mut().sort(at),
                _ => out.set(Some(items.try_borrow_mut().is_err())),
            };
            Effect::new(body);
        });
        cut(move || s.set(1));
        next_task().await;
        s.set(2);
        assert_eq!(shut.get(), Some(true), "cut {at}");
        scope.dispose();
        assert_eq!(*drops.borrow(), NONE, "cut {at}");
    }
}

#[page_test]
async fn a_poll_cut_while_it_changed_what_it_owns_has_ended() {
    start();
    for at in Items::CUTS {
        let (mut items, drops) = Items::new();
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let scope = Scope::new();
        scope.run(|| {
            poll_signal(
                move || {
                    count.set(count.get() + 1);
                    // The first sample is the signal's first value.
                    if count.get() == 2 {
                        items.sort(at);
                    }
                },
                PollRate::EveryFrame,
            )
        });
        while calls.get() < 2 {
            next_task().await;
        }
        frames(2).await;
        assert_eq!(calls.get(), 2, "cut {at}");
        scope.dispose();
        assert_eq!(*drops.borrow(), NONE, "cut {at}");
    }
}

/// And the surface takes another callback.
#[page_test]
async fn a_render_callback_cut_while_it_changed_what_it_owns_is_taken_out() {
    start();
    let document = web_sys::window().unwrap().document().unwrap();
    for at in Items::CUTS {
        let (mut items, drops) = Items::new();
        let surface = create_render_surface();
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        surface.set_render_callback(move |_, _, _| {
            count.set(count.get() + 1);
            items.sort(at);
        });
        let host = document.create_element("div").unwrap();
        document.body().unwrap().append_child(&host).unwrap();
        let mounted = surface.clone();
        let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |__scope| {
            rsx! {
                div { style: "width: 60px; height: 40px;",
                    RenderSurface { surface: Some(mounted.clone()) }
                }
            }
        });
        while calls.get() < 1 {
            next_task().await;
        }
        next_task().await;
        surface.request_frame();
        frames(2).await;
        assert_eq!(calls.get(), 1, "cut {at}");

        let again = Rc::new(Cell::new(false));
        let out = again.clone();
        surface.set_render_callback(move |_, _, _| out.set(true));
        surface.request_frame();
        while !again.get() {
            next_task().await;
        }
        root.unmount();
        host.remove();
        assert_eq!(*drops.borrow(), NONE, "cut {at}");
    }
}

/// Let `n` animation frames pass.
async fn frames(n: usize) {
    for _ in 0..n {
        let frame = js_sys::Promise::new(&mut |resolve, _| {
            web_sys::window()
                .unwrap()
                .request_animation_frame(&resolve)
                .unwrap();
        });
        wasm_bindgen_futures::JsFuture::from(frame).await.unwrap();
    }
    next_task().await;
}

/// `update`: the signal stays unusable, and says why.
#[page_test]
async fn a_signal_cut_in_a_change_is_not_dropped_and_names_the_panic() {
    start();
    for at in Items::CUTS {
        let (items, drops) = Items::new();
        let scope = Scope::new();
        let s = scope.run(|| Signal::new(items));
        cut(move || s.update(|items| items.sort(at)));
        next_task().await;
        let said = panic_of(move || s.set(Items::new().0)).await;
        assert!(said.contains("Items"), "{said}");
        assert!(said.contains(&format!("comparison {at} fails")), "{said}");
        scope.dispose();
        assert_eq!(*drops.borrow(), NONE, "cut {at}");
    }
}

/// `with`: the value may hold a cell that was being changed, so `update`, whose `&mut`
/// reaches past it, waits for a new value, and the old one is not dropped.
#[page_test]
async fn a_signal_cut_in_a_read_takes_a_new_value_and_the_old_one_is_not_dropped() {
    start();
    for at in Items::CUTS {
        let (items, drops) = Items::new();
        let s = Signal::new(RefCell::new(items));
        cut(move || s.with(|items| items.borrow_mut().sort(at)));
        next_task().await;
        assert!(s.with(|items| items.try_borrow().is_err()));
        let said = panic_of(move || s.update(|items| items.get_mut().sort(0))).await;
        assert!(said.contains("Give it a new value"), "{said}");

        let (new, new_drops) = Items::new();
        s.set(RefCell::new(new));
        s.update(|items| items.get_mut().sort(0));
        assert_eq!(*drops.borrow(), NONE, "cut {at}");
        s.set(RefCell::new(Items::new().0));
        assert_eq!(
            *new_drops.borrow(),
            [1; 8],
            "the new value is an ordinary one"
        );
    }

    // A value without a cell in it is as it was, for `update` too.
    let plain = Signal::new(vec![String::from("a")]);
    cut(move || plain.with(|_| panic!("in with")));
    next_task().await;
    plain.update(|list| list.push("b".into()));
    assert_eq!(plain.get(), ["a", "b"]);
}

thread_local! {
    static SAID: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Each test's first line. It notes every panic's message, for [`panic_of`], and must
/// come before the module's first panic: no hook can be set after one, which on the web
/// never ends.
fn start() {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            SAID.set(Some(info.to_string()));
            before(info);
        }));
    });
    rinch_web::install_runtime();
}

/// What `f` panics with.
async fn panic_of(f: impl FnOnce() + 'static) -> String {
    cut(f);
    let said = SAID.take().unwrap();
    next_task().await;
    said
}
