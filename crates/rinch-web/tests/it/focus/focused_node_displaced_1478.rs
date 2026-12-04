//! Taking the focused element out of place does not run the browser's focus
//! listeners with the document borrowed (issue #1478).
//!
//! Chrome fires `focusout` / `blur` (and `change`, for a modified field)
//! synchronously inside `removeChild`, `appendChild`, `insertBefore`,
//! `replaceChild`, `innerHTML =` and `textContent =` when the node that goes
//! holds the focus. rinch made each of those calls under the `borrow_mut` its
//! `NodeHandle` verb held, and rinch's own `focusout` listener asks every live
//! key entry (an open `Select` list) for `active_element()`, which borrows the
//! document again: "RefCell already mutably borrowed". The panic aborted the
//! listener, so the entry never heard the focus leave and the list stayed open.
//!
//! Every such verb now releases the focus first, with no borrow held
//! (`DomFocus::release_focus_within`): the listeners run against a free
//! document in which the node is still where it was, and then the node goes.
//!
//! Chrome also blurs the focused element inside three attribute writes
//! (`hidden` on it; `tabindex` / `contenteditable` removed from an element
//! focusable only through it). Only the browser knows which write is one, so
//! for those names the browser write itself is made first, with no borrow held
//! (`DomFocus::before_attribute_write`).
//!
//! Firefox fires nothing when a focused node is removed. Because the release
//! is rinch's own `blur()`, which fires `focusout` in every engine, the
//! removal fixtures do not depend on which engine they run in.
//!
//! A **move** of a connected node is different since #1483: where the browser
//! has `moveBefore` rinch-web moves with it, the focus stays and nothing is
//! released; where it does not, the move is the blur-first `insertBefore`
//! described above. The three move fixtures state both answers and branch on
//! the feature (`engine::has_move_before`); `move_keeps_focus_1483.rs` has the
//! rest.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- focus::focused_node_displaced_1478::
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use wasm_bindgen::JsCast;

use crate::engine;

mod hiding;
mod in_place;
mod removal;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn host() -> web_sys::Element {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    host
}

fn active_id() -> String {
    document()
        .active_element()
        .map(|el| el.id())
        .unwrap_or_default()
}

fn by_id(id: &str) -> web_sys::HtmlElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("no #{id}"))
        .dyn_into()
        .unwrap()
}

/// What the key entry's `on_focus_leave` saw when it ran: it is handler code,
/// so it reads the document through `NodeHandle`s.
#[derive(Default)]
struct Seen {
    /// How many times focus left the owner.
    left: Cell<u32>,
    /// Whether the owner still had a parent in the document then.
    attached: Cell<bool>,
    /// Whether a write through a handle landed (the node was not yet retired).
    wrote: Cell<bool>,
}

struct Fx {
    root: rinch_web::RootHandle,
    host: web_sys::Element,
    /// `<div id="wrap-{n}">`, holding the trigger.
    wrap: NodeHandle,
    /// `<{tag} id="trigger-{n}">`, focused, the owner of a live key entry.
    trigger: NodeHandle,
    /// `<button id="other-{n}">`, a sibling of `wrap`.
    other: NodeHandle,
    page: NodeHandle,
    seen: Rc<Seen>,
    n: &'static str,
    _keep: Rc<RefCell<Vec<rinch_core::DismissHandle>>>,
}

impl Fx {
    fn done(self) {
        self.root.unmount();
        self.host.remove();
    }

    /// The document is free again and nothing is left half done.
    fn assert_usable(&self) {
        self.other.set_attribute("data-after", "1");
        assert_eq!(
            by_id(&format!("other-{}", self.n))
                .get_attribute("data-after")
                .as_deref(),
            Some("1"),
            "a later write through a handle lands"
        );
    }

    fn assert_left_once(&self) {
        assert_eq!(
            self.seen.left.get(),
            1,
            "the entry heard focus leave its owner"
        );
        assert!(
            self.seen.attached.get(),
            "and its owner was still in the document when it heard"
        );
        assert!(
            self.seen.wrote.get(),
            "and a handle write from the listener landed"
        );
    }
}

/// `page > [wrap > trigger, other]`, the trigger focused and owning a live key
/// entry — an open `Select` list's shape, bare. `n` keeps ids unique per test,
/// so one red test cannot hand its stale nodes to the next.
fn fixture(tag: &str, n: &'static str) -> Fx {
    let host = host();
    let seen = Rc::new(Seen::default());
    let keep: Rc<RefCell<Vec<rinch_core::DismissHandle>>> = Default::default();
    type Slots = (NodeHandle, NodeHandle, NodeHandle, NodeHandle);
    let slots: Rc<RefCell<Option<Slots>>> = Default::default();
    let (sn, k, sl) = (seen.clone(), keep.clone(), slots.clone());
    let tag = tag.to_string();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let page = s.create_element("div");
        let wrap = s.create_element("div");
        wrap.set_attribute("id", &format!("wrap-{n}"));
        // `tag` is a tag name, optionally followed by an attribute that makes
        // it focusable.
        let mut parts = tag.split(' ');
        let trigger = s.create_element(parts.next().unwrap());
        match parts.next() {
            Some("tabindex") => trigger.set_attribute("tabindex", "0"),
            Some(attr) => trigger.set_attribute(attr, "true"),
            None => {}
        }
        trigger.set_attribute("id", &format!("trigger-{n}"));
        wrap.append_child(&trigger);
        page.append_child(&wrap);
        let other = s.create_element("button");
        other.set_attribute("id", &format!("other-{n}"));
        page.append_child(&other);
        let (sn, t) = (sn.clone(), trigger.clone());
        k.borrow_mut().push(rinch_core::push_key_handler(
            &trigger,
            |_| false,
            move || {
                sn.left.set(sn.left.get() + 1);
                sn.attached.set(
                    t.parent_node()
                        .and_then(|p| p.parent_node())
                        .is_some_and(|_| t.get_attribute("id").is_some()),
                );
                t.set_attribute("data-left", "1");
                sn.wrote
                    .set(t.get_attribute("data-left").as_deref() == Some("1"));
            },
        ));
        *sl.borrow_mut() = Some((page.clone(), wrap, trigger, other));
        page
    });
    let (page, wrap, trigger, other) = slots.borrow_mut().take().unwrap();
    by_id(&format!("trigger-{n}")).focus().unwrap();
    assert_eq!(
        active_id(),
        format!("trigger-{n}"),
        "positive control: the trigger holds the focus"
    );
    assert_eq!(seen.left.get(), 0, "positive control: nothing left yet");
    Fx {
        root,
        host,
        wrap,
        trigger,
        other,
        page,
        seen,
        n,
        _keep: keep,
    }
}

fn gone(id: &str) -> bool {
    document().get_element_by_id(id).is_none()
}

/// A modified field fires `change` when it loses the focus: an `onchange`
/// that writes through a handle runs before the field goes.
#[page_test]
fn removing_a_modified_focused_field_runs_onchange() {
    let host = host();
    let show = Signal::new(true);
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |__scope: &mut RenderScope| {
            let echo = __scope.create_element("p");
            echo.set_attribute("id", "echo-chg");
            let e = echo.clone();
            // A captured field: the hide only removes it.
            let field = rsx! {
                input { id: "field-chg", onchange: move |v: String| e.set_attribute("data-v", &v) }
            };
            let page = rsx! { div { if show.get() { {field.clone()} } } };
            page.append_child(&echo);
            page
        },
    );
    by_id("field-chg").focus().unwrap();
    let exec: js_sys::Function = js_sys::Reflect::get(&document(), &"execCommand".into())
        .unwrap()
        .dyn_into()
        .unwrap();
    let ok = exec
        .call3(
            &document(),
            &"insertText".into(),
            &false.into(),
            &"typed".into(),
        )
        .unwrap();
    assert!(ok.as_bool().unwrap_or(false), "positive control: typed");
    show.set(false);
    assert!(gone("field-chg"));
    assert_eq!(
        by_id("echo-chg").get_attribute("data-v").as_deref(),
        Some("typed"),
        "onchange's handle write landed"
    );
    root.unmount();
    host.remove();
}

/// Unmounting a root whose focused node owns a key entry that outlives the
/// root (registered outside any render).
#[page_test]
fn unmounting_a_root_that_holds_the_focused_owner() {
    let host = host();
    let slot: Rc<RefCell<Option<NodeHandle>>> = Default::default();
    let sl = slot.clone();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let page = s.create_element("div");
        let t = s.create_element("button");
        t.set_attribute("id", "trigger-unmount");
        page.append_child(&t);
        *sl.borrow_mut() = Some(t);
        page
    });
    let t = slot.borrow_mut().take().unwrap();
    let left = Rc::new(Cell::new(0u32));
    let l = left.clone();
    let _entry = rinch_core::push_key_handler(&t, |_| false, move || l.set(l.get() + 1));
    by_id("trigger-unmount").focus().unwrap();
    assert_eq!(active_id(), "trigger-unmount", "positive control");
    root.unmount();
    assert!(gone("trigger-unmount"));
    assert_eq!(left.get(), 1, "the entry heard focus leave");
    host.remove();
}

/// A listener that puts the focus back inside the subtree that is going. The
/// verb lets go of that focus too before it removes anything.
#[page_test]
fn a_listener_that_refocuses_inside_the_subtree_being_removed() {
    let host = host();
    let keep: Rc<RefCell<Vec<rinch_core::DismissHandle>>> = Default::default();
    let slots: Rc<RefCell<Option<(NodeHandle, NodeHandle)>>> = Default::default();
    let calls = Rc::new(Cell::new(0u32));
    let (k, sl, c) = (keep.clone(), slots.clone(), calls.clone());
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let page = s.create_element("div");
        let wrap = s.create_element("div");
        let mut mk = |id: &str, into: &NodeHandle| {
            let b = s.create_element("button");
            b.set_attribute("id", id);
            into.append_child(&b);
            b
        };
        let (t, z) = (mk("trigger-stubborn", &wrap), mk("z-stubborn", &wrap));
        page.append_child(&wrap);
        let other = mk("other-stubborn", &page);
        let c = c.clone();
        k.borrow_mut().push(rinch_core::push_key_handler(
            &t,
            |_| false,
            move || {
                c.set(c.get() + 1);
                // Once: the first time focus leaves, send it to a sibling
                // that is going as well.
                if c.get() == 1 {
                    z.focus();
                }
            },
        ));
        *sl.borrow_mut() = Some((wrap, other));
        page
    });
    let (wrap, other) = slots.borrow_mut().take().unwrap();
    by_id("trigger-stubborn").focus().unwrap();
    assert_eq!(active_id(), "trigger-stubborn", "positive control");
    wrap.remove();
    assert!(gone("trigger-stubborn") && gone("z-stubborn"), "removed");
    // An entry is told on every focus move that leaves its owner unfocused:
    // the trigger's blur, the `focusin` of the sibling the listener focused,
    // and that sibling's own blur, which is the second release. Without it
    // the sibling goes with the focus and its `focusout` runs under the
    // removal's borrow, so the third never arrives.
    // Chrome 153's count. No Firefox was measured for a `focus()` made from
    // inside a `blur()`'s own `focusout`, so there only the first is pinned.
    if engine::is_gecko() {
        assert!(
            calls.get() >= 1,
            "the entry heard the trigger lose the focus"
        );
    } else {
        assert_eq!(
            calls.get(),
            3,
            "the sibling the listener focused was released too"
        );
    }
    other.set_attribute("data-after", "1");
    assert_eq!(
        by_id("other-stubborn")
            .get_attribute("data-after")
            .as_deref(),
        Some("1")
    );
    root.unmount();
    host.remove();
}

thread_local! {
    static AFTER: Cell<Signal<u32>> = Cell::new(Signal::new(0));
}

/// A listener that puts the focus back inside the departing subtree **every**
/// time (a field that refocuses itself on blur). The last release keeps it
/// from coming back, so no listener runs inside the removal. One that did was
/// aborted there with the runtime's flush guard set, and from then on a plain
/// signal write no longer reached the DOM.
#[page_test]
fn a_listener_that_always_refocuses_inside_the_subtree_being_removed() {
    let host = host();
    let keep: Rc<RefCell<Vec<rinch_core::DismissHandle>>> = Default::default();
    let slots: Rc<RefCell<Option<(NodeHandle, NodeHandle)>>> = Default::default();
    let calls = Rc::new(Cell::new(0u32));
    let (k, sl, c) = (keep.clone(), slots.clone(), calls.clone());
    let after = AFTER.with(|a| a.get());
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let page = s.create_element("div");
        let wrap = s.create_element("div");
        wrap.set_attribute("id", "wrap-always");
        let mut mk = |id: &str, into: &NodeHandle| {
            let b = s.create_element("button");
            b.set_attribute("id", id);
            into.append_child(&b);
            b
        };
        let (t, z) = (mk("trigger-always", &wrap), mk("z-always", &wrap));
        page.append_child(&wrap);
        let other = mk("other-always", &page);
        // Asked afterwards: do effects still flush?
        let live = other.clone();
        s.create_effect(move || live.set_attribute("data-n", &after.get().to_string()));
        let c = c.clone();
        k.borrow_mut().push(rinch_core::push_key_handler(
            &t,
            |_| false,
            move || {
                c.set(c.get() + 1);
                if c.get() < 50 {
                    z.focus();
                }
            },
        ));
        *sl.borrow_mut() = Some((wrap, other));
        page
    });
    let (wrap, other) = slots.borrow_mut().take().unwrap();
    by_id("trigger-always").focus().unwrap();
    assert_eq!(active_id(), "trigger-always", "positive control");
    wrap.remove();
    assert!(gone("trigger-always") && gone("z-always"), "removed");
    assert!(calls.get() >= 1, "the entry heard the focus leave");
    assert!(calls.get() < 50, "and the listener was not still at it");
    assert!(
        !wrap.get_attribute("inert").is_some(),
        "the node is not left inert"
    );
    other.set_attribute("data-after", "1");
    after.set(7);
    assert_eq!(
        by_id("other-always").get_attribute("data-n").as_deref(),
        Some("7"),
        "a signal write after the removal still reaches the DOM"
    );
    // It comes back usable (#719): something in it takes the focus again.
    other.insert_after(&wrap);
    by_id("z-always").focus().unwrap();
    assert_eq!(active_id(), "z-always", "not left inert");
    root.unmount();
    host.remove();
}

/// A verb the browser refuses moves nothing, so it does not cost the focus.
#[page_test]
fn a_move_that_cannot_happen_keeps_the_focus() {
    let f = fixture("button", "refused");
    // `other` is not a child of `wrap`: `insertBefore` throws.
    f.wrap.insert_before(&f.trigger, &f.other);
    assert_eq!(active_id(), "trigger-refused", "refused insert_before");
    // A node into its own descendant: a hierarchy error.
    f.trigger.append_child(&f.wrap);
    assert_eq!(active_id(), "trigger-refused", "refused cyclic append");
    f.trigger.insert_after(&f.page);
    assert_eq!(
        active_id(),
        "trigger-refused",
        "refused cyclic insert_after"
    );
    // Not `other`'s child.
    f.other.remove_child(&f.wrap);
    assert_eq!(active_id(), "trigger-refused", "refused remove_child");
    // A node replaced by itself, and by its own ancestor.
    f.wrap.replace_with(&f.wrap);
    f.trigger.replace_with(&f.page);
    assert_eq!(active_id(), "trigger-refused", "refused replace_with");
    assert_eq!(f.seen.left.get(), 0, "focus never left");
    assert_eq!(
        by_id("trigger-refused").parent_element().unwrap().id(),
        "wrap-refused",
        "and nothing moved"
    );
    // Positive control: the same verb, when it can run, moves the node, and
    // takes the focus unless the browser moves it in place (#1483).
    f.page.insert_before(&f.wrap, &f.other);
    f.page.append_child(&f.wrap);
    assert!(
        by_id("wrap-refused").next_element_sibling().is_none(),
        "it moved to the end"
    );
    if engine::has_move_before() {
        assert_eq!(active_id(), "trigger-refused");
    } else {
        assert_ne!(active_id(), "trigger-refused");
    }
    f.done();
}

/// What the guide does **not** promise: a field the hidden branch *built* has
/// had its handlers freed before it goes (the branch's scope is disposed
/// first), so its `onchange` commits nothing. Only a captured field, or one
/// removed directly, still has a handler to run
/// (`removing_a_modified_focused_field_runs_onchange`).
#[page_test]
fn a_field_the_hidden_branch_built_commits_nothing() {
    let host = host();
    let show = Signal::new(true);
    let got = Signal::new(String::from("untouched"));
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |__scope: &mut RenderScope| {
            rsx! {
                div {
                    if show.get() {
                        input { id: "field-built", onchange: move |v: String| got.set(v) }
                    }
                }
            }
        },
    );
    by_id("field-built").focus().unwrap();
    let exec: js_sys::Function = js_sys::Reflect::get(&document(), &"execCommand".into())
        .unwrap()
        .dyn_into()
        .unwrap();
    let ok = exec
        .call3(
            &document(),
            &"insertText".into(),
            &false.into(),
            &"typed".into(),
        )
        .unwrap();
    assert!(ok.as_bool().unwrap_or(false), "positive control: typed");
    show.set(false);
    assert!(gone("field-built"), "hidden");
    assert_eq!(got.get(), "untouched", "its handler was already freed");
    root.unmount();
    host.remove();
}

/// Counts `document.activeElement` reads and `Node.contains` calls.
const COUNTERS: &str = r#"(function(){
 if(window.__ae!==undefined){window.__ae=0;window.__ct=0;return 0;}
 const d=Object.getOwnPropertyDescriptor(Document.prototype,'activeElement');
 window.__ae=0;window.__ct=0;
 Object.defineProperty(Document.prototype,'activeElement',{get(){window.__ae++;return d.get.call(this)},configurable:true});
 const c=Node.prototype.contains;
 Node.prototype.contains=function(o){window.__ct++;return c.call(this,o)};
 return 0;})()"#;

fn js(src: &str) -> f64 {
    js_sys::eval(src).unwrap().as_f64().unwrap_or(-1.0)
}

/// The cost side: asking "is the focus in there" before every structural verb
/// and text write is free while nothing holds the focus, and a text write to a
/// text node never asks where the focus is.
#[page_test]
fn asking_costs_no_browser_call_while_nothing_is_focused() {
    let host = host();
    let rows = Signal::new(Vec::<u32>::new());
    let tick = Signal::new(0u32);
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |__scope: &mut RenderScope| {
            rsx! {
                div {
                    input { id: "cost-in" }
                    p { id: "cost-tick", {|| tick.get().to_string()} }
                    ul { id: "cost-ul",
                        for n in rows.get() {
                            li { key: n, span { {n.to_string()} } }
                        }
                    }
                }
            }
        },
    );
    // Whatever an earlier test left focused, let it go.
    by_id("cost-in").focus().unwrap();
    by_id("cost-in").blur().unwrap();
    js(COUNTERS);
    let _ = document().active_element();
    let _ = document().body().unwrap().contains(None);
    assert_eq!(
        (js("window.__ae"), js("window.__ct")),
        (1.0, 1.0),
        "positive control: the counters count"
    );

    js(COUNTERS);
    rows.set((0..200).collect());
    for i in 1..=100 {
        tick.set(i);
    }
    rows.set((0..200).rev().collect());
    rows.set(Vec::new());
    assert_eq!(
        by_id("cost-tick").text_content().as_deref(),
        Some("100"),
        "positive control: the updates ran"
    );
    assert_eq!(
        (js("window.__ae"), js("window.__ct")),
        (0.0, 0.0),
        "nothing focused: no activeElement read, no contains call"
    );

    // With a field focused elsewhere on the page, a reactive text update (a
    // write to a text node) still asks neither.
    by_id("cost-in").focus().unwrap();
    assert_eq!(active_id(), "cost-in", "positive control: focused");
    js(COUNTERS);
    for i in 101..=200 {
        tick.set(i);
    }
    assert_eq!(by_id("cost-tick").text_content().as_deref(), Some("200"));
    assert_eq!(
        (js("window.__ae"), js("window.__ct")),
        (0.0, 0.0),
        "a text node holds no focused child"
    );
    // And a structural verb does ask, so the flag is not simply stuck off.
    rows.set(vec![1]);
    assert!(js("window.__ae") >= 1.0, "positive control: it asks now");
    assert_eq!(active_id(), "cost-in", "and the field kept the focus");
    root.unmount();
    host.remove();
}
