//! An editable rich-text editor is a Tab stop with no `tabindex`, on the web
//! (#3474; desktop's is #3470).
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- editor::editor_tab_stop_3474::
//! ```
//!
//! Chrome puts an editable `contenteditable` in the sequential focus order at
//! `0` and leaves a non-editable element out; an explicit `tabindex` wins
//! either way. The editor's container is not `contenteditable`, and the
//! hidden capture textarea that holds its keyboard is `tabindex="-1"`, so the
//! browser's Tab skipped an editor the app had not given a `tabindex`.
//!
//! A synthetic `keydown` moves no focus, so the browser's own Tab is asked
//! about through what it walks: the container's `tabIndex` (the browser's
//! answer, which is the order it tabs in) and a `focus()` of it, which is what
//! its Tab does on arriving. Inside a focus trap rinch moves the focus itself,
//! and there the Tab key is pressed. A trusted Tab, in Chrome, is in
//! `tests/editor_node_view_real_tab.rs`.

use crate::page_frame::page_test;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::element::ThemeProviderProps;
use rinch_web::{EditorHandle, RootHandle, create_editor};
use wasm_bindgen::JsCast;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

const HOST_MARKER: &str = "data-test-host-tab-stop-3474";

thread_local! {
    /// The root a fixture mounted, so the next fixture can unmount one a failed
    /// test left behind (a failed assertion never reaches its own `teardown`).
    static LIVE_ROOT: std::cell::Cell<Option<RootHandle>> = const { std::cell::Cell::new(None) };
}

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    handle: EditorHandle,
    /// The container, as the app holds it.
    node: NodeHandle,
}

fn button(scope: &mut RenderScope, name: &str) -> NodeHandle {
    let b = scope.create_element("button");
    b.set_attribute("data-test-button", name);
    b.set_attribute("style", "width: 80px; height: 24px");
    b
}

impl Fixture {
    /// `before` · editor · `after`, inside a focus trap when `trapped`, the
    /// container given `tabindex` when it is `Some`. Nothing is focused.
    fn mount(trapped: bool, tabindex: Option<&'static str>) -> Self {
        if let Some(stale) = LIVE_ROOT.with(|r| r.take()) {
            stale.unmount();
        }
        if let Ok(stale) = document().query_selector_all(&format!("[{HOST_MARKER}]")) {
            for i in 0..stale.length() {
                if let Some(node) = stale.item(i)
                    && let Ok(el) = node.dyn_into::<web_sys::Element>()
                {
                    el.remove();
                }
            }
        }
        if let Some(el) = document()
            .active_element()
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        {
            el.blur().ok();
        }
        let host = document().create_element("div").unwrap();
        host.set_attribute(HOST_MARKER, "").unwrap();
        host.set_attribute(
            "style",
            "font-family: monospace; font-size: 16px; line-height: 24px; padding: 20px;",
        )
        .unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let handle = create_editor();
        assert!(handle.load_html("<p>text</p>"));
        let mounted = handle.clone();
        let slot: std::rc::Rc<std::cell::RefCell<Option<NodeHandle>>> = Default::default();
        let slot_in = slot.clone();
        let root = rinch_web::mount_into(
            &host,
            ThemeProviderProps::default(),
            move |scope: &mut RenderScope| {
                let wrapper = scope.create_element("div");
                if trapped {
                    wrapper.set_attribute("data-trap-focus", "");
                }
                wrapper.append_child(&button(scope, "before"));
                let container = mounted.mount(scope);
                container.set_attribute("style", "width: 300px; min-height: 24px");
                if let Some(t) = tabindex {
                    container.set_attribute("tabindex", t);
                }
                wrapper.append_child(&container);
                wrapper.append_child(&button(scope, "after"));
                *slot_in.borrow_mut() = Some(container);
                wrapper
            },
        );
        LIVE_ROOT.with(|r| r.set(Some(root)));
        let node = slot.borrow_mut().take().expect("captured at mount");
        Self {
            root,
            host,
            handle,
            node,
        }
    }

    fn button(&self, name: &str) -> web_sys::HtmlElement {
        self.host
            .query_selector(&format!("[data-test-button={name}]"))
            .unwrap()
            .unwrap_or_else(|| panic!("no button {name}"))
            .dyn_into()
            .unwrap()
    }

    fn container(&self) -> web_sys::HtmlElement {
        self.host
            .query_selector("[data-pm-editor]")
            .unwrap()
            .expect("the editor's container")
            .dyn_into()
            .unwrap()
    }

    /// Whether the editor holds the keyboard: the capture textarea has the
    /// browser's focus.
    fn editor_has_keyboard(&self) -> bool {
        document()
            .active_element()
            .is_some_and(|a| a.has_attribute("data-pm-capture"))
    }

    fn active_is(&self, el: &web_sys::Element) -> bool {
        document().active_element().as_ref() == Some(el)
    }

    fn teardown(self) {
        LIVE_ROOT.with(|r| r.take());
        self.root.unmount();
        self.host.remove();
    }
}

fn describe_active() -> String {
    document()
        .active_element()
        .map(|e| e.outer_html().chars().take(120).collect())
        .unwrap_or_else(|| "nothing".into())
}

/// A `keydown` where the browser would send it, the focused element; answers
/// whether it was `preventDefault`ed.
fn key(k: &str, code: &str, shift: bool) -> bool {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key(k);
    init.set_code(code);
    init.set_shift_key(shift);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    let target: web_sys::EventTarget = match document().active_element() {
        Some(el) => el.into(),
        None => document().body().unwrap().into(),
    };
    target.dispatch_event(&ev).unwrap();
    ev.default_prevented()
}

/// The browser's own answer: an editable editor is in the Tab order at `0`, a
/// read-only one is not, and switching read-only off again puts it back. The
/// app still reads no `tabindex` on the container, as on desktop, which
/// computes the stop and writes nothing.
#[page_test]
fn an_editable_editor_is_a_tab_stop_and_a_read_only_one_is_not() {
    let f = Fixture::mount(false, None);
    assert_eq!(
        f.container().tab_index(),
        0,
        "Chrome: an editable contenteditable is a stop at 0"
    );
    assert_eq!(
        f.node.get_attribute("tabindex"),
        None,
        "nothing the app wrote"
    );
    f.handle.set_read_only(true);
    assert_eq!(f.container().tab_index(), -1, "read-only: no stop");
    assert!(!f.container().has_attribute("tabindex"));
    f.handle.set_read_only(false);
    assert_eq!(f.container().tab_index(), 0, "editable again: a stop again");
    f.teardown();
}

/// An explicit `tabindex` wins, as on a `contenteditable`: `-1` takes an
/// editable editor out of the order, a positive one orders a read-only one,
/// and removing the app's own brings the implied stop back.
#[page_test]
fn an_explicit_tabindex_wins_over_the_implied_one() {
    let f = Fixture::mount(false, Some("-1"));
    assert_eq!(f.container().tab_index(), -1, "tabindex=-1: not tabbable");
    assert_eq!(f.node.get_attribute("tabindex").as_deref(), Some("-1"));
    f.handle.set_read_only(true);
    f.handle.set_read_only(false);
    assert_eq!(
        f.container().tab_index(),
        -1,
        "a switch keeps the app's own"
    );
    f.node.remove_attribute("tabindex");
    assert_eq!(
        f.container().tab_index(),
        0,
        "the app's gone: implied again"
    );
    assert_eq!(f.node.get_attribute("tabindex"), None);
    f.teardown();

    let f = Fixture::mount(false, Some("2"));
    f.handle.set_read_only(true);
    assert_eq!(f.container().tab_index(), 2, "read-only, with the app's 2");
    f.node.remove_attribute("tabindex");
    assert_eq!(f.container().tab_index(), -1, "read-only, nothing written");
    f.teardown();
}

/// What the browser's Tab does on arriving at the container, a `focus()` of
/// it, gives the editor the keyboard: the capture textarea holds the focus
/// and a typed character goes into the document. With an app's `tabindex` too,
/// where the container used to keep the focus and the keys went nowhere.
#[page_test]
fn a_focus_on_the_container_gives_the_editor_the_keyboard() {
    for tabindex in [None, Some("0")] {
        let f = Fixture::mount(false, tabindex);
        f.button("before").focus().unwrap();
        assert!(f.active_is(&f.button("before")), "precondition");
        f.container().focus().unwrap();
        assert!(
            f.editor_has_keyboard(),
            "tabindex={tabindex:?}: the editor has the keyboard, the focus is on {}",
            describe_active()
        );
        let before = f.handle.doc().content_size();
        assert!(key("x", "KeyX", false), "tabindex={tabindex:?}: consumed");
        assert_eq!(
            f.handle.doc().content_size(),
            before + 1,
            "tabindex={tabindex:?}: the x was typed"
        );
        f.teardown();
    }
}

/// Inside a focus trap rinch moves the focus: Tab from `before` gives the
/// editor the keyboard, the next Tab lets go of it for `after`, and Shift+Tab
/// comes back. A read-only editor is stepped over.
#[page_test]
fn a_trapped_tab_stops_at_an_editable_editor() {
    let f = Fixture::mount(true, None);
    f.button("before").focus().unwrap();
    assert!(key("Tab", "Tab", false), "the trap's Tab is rinch's");
    assert!(
        f.editor_has_keyboard(),
        "Tab from `before`: the editor has the keyboard, the focus is on {}",
        describe_active()
    );
    assert!(key("Tab", "Tab", false), "consumed");
    assert!(
        f.active_is(&f.button("after")),
        "Tab from the editor: `after`, the focus is on {}",
        describe_active()
    );
    assert!(key("Tab", "Tab", true), "consumed");
    assert!(
        f.editor_has_keyboard(),
        "Shift+Tab from `after`: the editor, the focus is on {}",
        describe_active()
    );
    f.teardown();

    let f = Fixture::mount(true, None);
    f.handle.set_read_only(true);
    f.button("before").focus().unwrap();
    assert!(key("Tab", "Tab", false), "consumed");
    assert!(
        f.active_is(&f.button("after")),
        "read-only: stepped over, the focus is on {}",
        describe_active()
    );
    f.teardown();
}
