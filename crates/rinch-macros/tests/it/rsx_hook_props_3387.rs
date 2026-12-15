//! A component's hook prop, an `on*` field of type `Rc<dyn Fn(..) -> R>` (or
//! `Option` of one), is set from `rsx!` with a plain closure or an `Rc` of
//! that type (issue #3387). `MenuKeyHook` (`DropdownMenu`'s and
//! `ContextMenu`'s `on_key`) is one: before, no value written in `rsx!` could
//! reach it, as `IntoEventHandler` had no impl for it.
//!
//! Every shape `IntoEventHandler` covers is written here once with a closure
//! and once with a ready `Rc`, on both codegen paths: a component built once
//! (`IntoEventHandler::into_event_handler`) and a re-rendering one, whose
//! props are converted in each render under the caller's owner
//! (`CallerHandler::prop`). Each component calls its hooks as it renders and
//! writes the answers on its root, so the tests read back what the closure
//! they wrote returned.

use rinch::prelude::*;
use rinch_core::dom::DomTree;
use rinch_core::dom::mock::MockDomDocument;
use std::cell::RefCell;
use std::rc::Rc;

/// The document comes back too: a `NodeHandle` holds it weakly.
fn mount(
    build: impl FnOnce(&mut RenderScope) -> NodeHandle,
) -> (Rc<RefCell<MockDomDocument>>, RenderScope, NodeHandle) {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let root = build(&mut scope);
    (doc, scope, root)
}

type KeyHook = Rc<dyn Fn(&KeyEventData) -> bool>;

fn key(k: &str) -> KeyEventData {
    KeyEventData::new(k, "")
}

/// One hook prop of every covered shape, called as it renders. `label` is
/// there so a caller can make it re-render.
#[component]
fn Hooks(
    label: String,
    on_key: Option<KeyHook>,
    on_len: Option<Rc<dyn Fn(&str) -> usize>>,
    on_count: Option<Rc<dyn Fn() -> u32>>,
    on_pair: Option<Rc<dyn Fn(f32, f32) -> bool>>,
    on_triple: Option<Rc<dyn Fn(u8, u8, u8) -> u32>>,
) -> NodeHandle {
    let root = __scope.create_element("div");
    root.set_attribute("data-label", &label);
    let answers = [
        on_key.map(|h| h(&key("x")).to_string()),
        on_len.map(|h| h("four").to_string()),
        on_count.map(|h| h().to_string()),
        on_pair.map(|h| h(1.0, 2.0).to_string()),
        on_triple.map(|h| h(1, 2, 3).to_string()),
    ];
    let answers: Vec<String> = answers
        .into_iter()
        .map(|a| a.unwrap_or_else(|| "-".into()))
        .collect();
    root.set_attribute("data-answers", &answers.join(" "));
    root
}

/// The `Hooks` root at or below `node`.
fn find_hooks(node: &NodeHandle) -> Option<NodeHandle> {
    if node.get_attribute("data-answers").is_some() {
        return Some(node.clone());
    }
    node.children().iter().find_map(find_hooks)
}

/// What the hooks answered, in field order (`-` for an unset one).
fn answers(root: &NodeHandle) -> String {
    let hooks = find_hooks(root).expect("the Hooks root");
    hooks.get_attribute("data-answers").unwrap()
}

#[test]
fn closures_convert_to_every_hook_shape() {
    let (_doc, _scope, root) = mount(|__scope| {
        rsx! {
            Hooks {
                on_key: move |k: &KeyEventData| k.key == "x",
                on_len: |s: &str| s.len(),
                on_count: || 7u32,
                on_pair: |a: f32, b: f32| a < b,
                on_triple: |a: u8, b: u8, c: u8| u32::from(a) + u32::from(b) + u32::from(c),
            }
        }
    });
    assert_eq!(answers(&root), "true 4 7 true 6");
}

#[test]
fn a_ready_rc_passes_through() {
    let on_key: KeyHook = Rc::new(|k: &KeyEventData| k.key == "y");
    let on_len: Rc<dyn Fn(&str) -> usize> = Rc::new(|s: &str| s.len() * 2);
    let on_count: Rc<dyn Fn() -> u32> = Rc::new(|| 9);
    let (_doc, _scope, root) = mount(|__scope| {
        rsx! { Hooks { on_key: on_key, on_len: on_len, on_count: on_count } }
    });
    assert_eq!(answers(&root), "false 8 9 - -");
}

/// A re-rendering component converts its hook props in every render, through
/// `CallerHandler::prop`; the closure it was written with answers each time.
#[test]
fn a_rerendering_component_converts_them_each_render() {
    let label = Signal::new("a".to_string());
    let calls = Rc::new(RefCell::new(0));
    let calls_in = calls.clone();
    let (_doc, _scope, root) = mount(|__scope| {
        rsx! {
            div {
                Hooks {
                    label: {move || label.get()},
                    on_key: {
                        let calls = calls_in.clone();
                        move |k: &KeyEventData| {
                            *calls.borrow_mut() += 1;
                            k.key == "x"
                        }
                    },
                    on_len: |s: &str| s.len() + 1,
                }
            }
        }
    });
    let label_of = || find_hooks(&root).and_then(|h| h.get_attribute("data-label"));
    assert_eq!(answers(&root), "true 5 - - -");
    assert_eq!(*calls.borrow(), 1);
    label.set("b".into());
    assert_eq!(
        label_of().as_deref(),
        Some("b"),
        "positive control: it re-rendered"
    );
    assert_eq!(answers(&root), "true 5 - - -");
    assert_eq!(*calls.borrow(), 2, "the re-render called the same closure");
}

/// The menus' own `on_key` (`MenuKeyHook`) takes a closure: a compile test.
#[test]
fn the_menus_on_key_takes_a_closure() {
    let (_doc, _scope, _root) = mount(|__scope| {
        rsx! {
            div {
                DropdownMenu {
                    on_key: move |k: &KeyEventData| k.key == "q",
                    DropdownMenuTarget { button { "Open" } }
                    DropdownMenuDropdown { DropdownMenuItem { "Item" } }
                }
                ContextMenu {
                    on_key: |_: &KeyEventData| false,
                    ContextMenuTarget { div {} }
                    ContextMenuDropdown { DropdownMenuItem { "Item" } }
                }
            }
        }
    });
}
