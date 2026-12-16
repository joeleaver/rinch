//! The window's bridge, driven as the runtime drives it: an assistive
//! technology attaches (the fake adapter), `A11yActivate` installs the tree,
//! each turn's `sync` sends what changed, and every update is applied to an
//! `accesskit_consumer` tree as a platform adapter would apply it.

use std::cell::RefCell;
use std::rc::Rc;

use accesskit::{
    Action, ActionData, ActionRequest, NodeId, Role, TextPosition, TextSelection, TreeId,
};
use accesskit_consumer::{Tree, TreeChangeHandler};
use rinch_core::dom::RenderScope;

use super::WindowA11y;
use crate::app::{FocusTarget, RinchApp};
use crate::editor::EditorHandle;

struct Quiet;
impl TreeChangeHandler for Quiet {
    fn node_added(&mut self, _: &accesskit_consumer::Node) {}
    fn node_updated(&mut self, _: &accesskit_consumer::Node, _: &accesskit_consumer::Node) {}
    fn focus_moved(
        &mut self,
        _: Option<&accesskit_consumer::Node>,
        _: Option<&accesskit_consumer::Node>,
    ) {
    }
    fn node_removed(&mut self, _: &accesskit_consumer::Node) {}
}

/// What the test page holds.
struct Page {
    input: u64,
    editor: u64,
    handle: EditorHandle,
}

/// A text field and an editor.
fn page() -> (RinchApp, Page) {
    let slot: Rc<RefCell<Option<Page>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let input = scope.create_element("input");
        input.set_attribute("aria-label", "Name");
        root.append_child(&input);
        let (container, handle) = crate::editor::mount_editor(scope);
        handle.load_html("<p>hello world</p>");
        container.set_attribute("aria-label", "Notes");
        container.set_attribute("style", "width: 400px; height: 200px");
        root.append_child(&container);
        *slot_in.borrow_mut() = Some(Page {
            input: input.node_id().0,
            editor: container.node_id().0,
            handle,
        });
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let page = slot.borrow_mut().take().unwrap();
    (app, page)
}

/// The bridge with an assistive technology attached and its first (whole)
/// tree sent, and the consumer that received it.
fn attached(app: &RinchApp) -> (WindowA11y, Tree) {
    let mut a11y = WindowA11y::new(1);
    a11y.adapter.attach();
    a11y.activate(app, None);
    a11y.sync(app, "Window", 1.0);
    assert_eq!(a11y.adapter.sent.len(), 1);
    let first = a11y.adapter.sent.remove(0);
    assert!(first.tree.is_some(), "the first update is the whole tree");
    (a11y, Tree::new(first, true))
}

/// Apply every update the bridge sent since the last call.
fn apply(a11y: &mut WindowA11y, consumer: &mut Tree) -> usize {
    let sent = std::mem::take(&mut a11y.adapter.sent);
    let n = sent.len();
    for update in sent {
        consumer.update_and_process_changes(update, &mut Quiet);
    }
    n
}

fn local(consumer: &Tree, node: &accesskit_consumer::Node) -> NodeId {
    consumer.state().locate_node(node.id()).unwrap().0
}

#[test]
fn with_no_assistive_technology_nothing_is_built() {
    let (app, _page) = page();
    let mut a11y = WindowA11y::new(1);
    a11y.sync(&app, "Window", 1.0);
    assert!(a11y.active.is_none());
    assert!(a11y.adapter.sent.is_empty());
    assert!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .a11y_changes
            .is_none()
    );
}

#[test]
fn the_window_is_named_and_the_editor_is_merged_in() {
    let (app, page) = page();
    let (_a11y, consumer) = attached(&app);
    let state = consumer.state();
    let root = state.root();
    assert_eq!(root.role(), Role::Window);
    assert_eq!(root.label().as_deref(), Some("Window"));
    let input = state
        .node_by_tree_local_id(NodeId(page.input + 1), TreeId::ROOT)
        .unwrap();
    assert_eq!(input.role(), Role::TextInput);
    assert_eq!(input.label().as_deref(), Some("Name"));
    let editor = state
        .node_by_tree_local_id(NodeId(page.editor + 1), TreeId::ROOT)
        .unwrap();
    assert_eq!(editor.role(), Role::Document);
    assert_eq!(editor.label().as_deref(), Some("Notes"));
    let run = editor.children().next().unwrap().children().next().unwrap();
    assert_eq!(run.value().as_deref(), Some("hello world"));
}

#[test]
fn focus_follows_the_arbiter_and_a_quiet_turn_sends_nothing() {
    let (mut app, page) = page();
    let (mut a11y, mut consumer) = attached(&app);
    a11y.sync(&app, "Window", 1.0);
    assert_eq!(apply(&mut a11y, &mut consumer), 0, "nothing changed");

    app.set_focus_target(FocusTarget::Input(page.input));
    a11y.sync(&app, "Window", 1.0);
    assert_eq!(apply(&mut a11y, &mut consumer), 1);
    let focus = consumer.state().focus().map(|n| local(&consumer, &n));
    assert_eq!(focus, Some(NodeId(page.input + 1)));

    app.set_focus_target(FocusTarget::Editor(page.editor));
    a11y.sync(&app, "Window", 1.0);
    apply(&mut a11y, &mut consumer);
    let focus = consumer.state().focus().map(|n| local(&consumer, &n));
    assert_eq!(focus, Some(NodeId(page.editor + 1)));
}

#[test]
fn an_edit_in_the_editor_is_sent_and_a_screen_readers_selection_moves_its_caret() {
    let (app, page) = page();
    let (mut a11y, mut consumer) = attached(&app);
    page.handle.load_html("<p>goodbye</p>");
    a11y.sync(&app, "Window", 1.0);
    assert_eq!(apply(&mut a11y, &mut consumer), 1);
    let state = consumer.state();
    let editor = state
        .node_by_tree_local_id(NodeId(page.editor + 1), TreeId::ROOT)
        .unwrap();
    let run = editor.children().next().unwrap().children().next().unwrap();
    assert_eq!(run.value().as_deref(), Some("goodbye"));

    let run_id = local(&consumer, &run);
    let request = ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node: NodeId(page.editor + 1),
        data: Some(ActionData::SetTextSelection(TextSelection {
            anchor: TextPosition {
                node: run_id,
                character_index: 1,
            },
            focus: TextPosition {
                node: run_id,
                character_index: 4,
            },
        })),
    };
    assert_eq!(a11y.action(&app, &request), Some(super::A11yStep::Done));
    let selection = page.handle.selection();
    // The run's text starts at position 1, inside the paragraph.
    assert_eq!((selection.from().0, selection.to().0), (2, 5));
}

#[test]
fn an_assistive_technology_that_comes_back_gets_the_whole_tree_again() {
    let (app, _page) = page();
    let (mut a11y, _consumer) = attached(&app);
    // It left and came back before the main thread heard of either.
    a11y.adapter.attach();
    a11y.sync(&app, "Window", 1.0);
    assert_eq!(a11y.adapter.sent.len(), 1);
    assert!(a11y.adapter.sent[0].tree.is_some());
    // And once the main thread hears it left, the window costs nothing.
    a11y.deactivate(&app);
    assert!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .a11y_changes
            .is_none()
    );
    a11y.sync(&app, "Window", 1.0);
    assert_eq!(a11y.adapter.sent.len(), 1);
}

#[test]
fn one_that_comes_back_while_an_increment_is_built_gets_the_whole_tree() {
    let (mut app, page) = page();
    let (mut a11y, _consumer) = attached(&app);
    // A change, so this turn has an increment to send...
    app.set_focus_target(FocusTarget::Input(page.input));
    // ...and the adapter re-activates after the flag was first read.
    a11y.adapter.reattach_in_update = true;
    a11y.sync(&app, "Window", 1.0);
    assert_eq!(a11y.adapter.sent.len(), 1);
    assert!(
        a11y.adapter.sent[0].tree.is_some(),
        "the update built under the lock is the whole tree"
    );
    assert!(!a11y.needs_full.load(std::sync::atomic::Ordering::Acquire));
}
