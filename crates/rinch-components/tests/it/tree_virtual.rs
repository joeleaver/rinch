//! A windowed `Tree` (`virtualize`) on `MockDomDocument`: which rows are in
//! the DOM, where they sit, and the keyboard, focus and drag behaviours that
//! must survive rows coming and going. The mock lays nothing out, so the
//! view is the tree's unmeasured one (30 rows); `rinch/src/app/
//! tree_virtual_tests.rs` drives a laid-out tree through the real event path.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_components::{DropZone, TreeSlot, get_tree_expanded_state};
use rinch_components::{Tree, TreeDrop, TreeNodeData, UseTreeOptions, UseTreeReturn};
use rinch_core::Component;
use rinch_core::dom::traits::DomTree;
use rinch_core::dom::{NodeHandle, RenderScope, mock::MockDomDocument};
use rinch_core::element::ValueCallback;
use rinch_core::events::{
    self, ClickContext, EventHandlerId, KeyEventData, ScrollEvent, set_click_context,
};

use crate::common::{collect_by_class, find_by_class};

const ROW: f32 = 20.0;
/// The tree's view before it is laid out, in rows (`window::UNMEASURED_VIEW_ROWS`).
const VIEW_ROWS: usize = 30;
const OVERSCAN: usize = 8;

/// Ten folders `f0`..`f9` of 99 files `fI-J` each: 1,000 rows when open.
fn data() -> Vec<TreeNodeData> {
    (0..10)
        .map(|i| {
            TreeNodeData::new(format!("f{i}"), format!("Folder {i}")).with_children(
                (0..99)
                    .map(|j| TreeNodeData::new(format!("f{i}-{j}"), format!("File {i}.{j}")))
                    .collect(),
            )
        })
        .collect()
}

/// The value of the row drawn `index`th when every folder is open.
fn value_at(index: usize) -> String {
    let (folder, offset) = (index / 100, index % 100);
    if offset == 0 {
        format!("f{folder}")
    } else {
        format!("f{folder}-{}", offset - 1)
    }
}

struct Mounted {
    _doc: Rc<RefCell<MockDomDocument>>,
    _scope: RenderScope,
    root: NodeHandle,
    state: UseTreeReturn,
    drops: Rc<RefCell<Vec<TreeDrop>>>,
}

fn mount(virtualize: bool, proto: impl FnOnce(Tree) -> Tree) -> Mounted {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let data = data();
    let state = UseTreeReturn::new(UseTreeOptions {
        initial_expanded: get_tree_expanded_state(&data, &["*"]),
        ..Default::default()
    });
    let drops = Rc::new(RefCell::new(Vec::new()));
    let sink = drops.clone();
    let tree = proto(Tree {
        data,
        tree: Some(state),
        virtualize,
        row_height: ROW,
        overscan: OVERSCAN,
        ondrop: Some(ValueCallback::new(move |d| sink.borrow_mut().push(d))),
        ..Default::default()
    });
    let root = tree.render(&mut scope, &[]);
    scope.parent().append_child(&root);
    Mounted {
        _doc: doc,
        _scope: scope,
        root,
        state,
        drops,
    }
}

impl Mounted {
    /// The rows in the DOM, top to bottom, by value.
    fn rows(&self) -> Vec<String> {
        self.row_boxes()
            .iter()
            .map(|r| r.get_attribute("data-value").unwrap())
            .collect()
    }

    fn row_boxes(&self) -> Vec<NodeHandle> {
        let mut out = Vec::new();
        collect_by_class(&self.root, "rinch-tree__node", &mut out);
        out
    }

    fn row(&self, value: &str) -> NodeHandle {
        self.row_boxes()
            .into_iter()
            .find(|r| r.get_attribute("data-value").as_deref() == Some(value))
            .unwrap_or_else(|| panic!("row {value} is drawn"))
    }

    /// The row's content box, the treeitem.
    fn item(&self, value: &str) -> NodeHandle {
        find_by_class(&self.row(value), "rinch-tree__node-content").unwrap()
    }

    fn scroll_to(&self, top: f32) {
        let id: usize = self
            .root
            .get_attribute("data-onscroll")
            .expect("a windowed tree hears its scroll")
            .parse()
            .unwrap();
        assert!(events::dispatch_scroll_event(
            EventHandlerId(id),
            ScrollEvent::new(top as f64, 0.0)
        ));
    }

    fn press(&self, key: &str) -> bool {
        events::dispatch_keyboard_event(&KeyEventData::new(key, key))
    }

    /// Run the handler `attr` (`data-ondragstart`, ...) of the row's content.
    fn fire(&self, value: &str, attr: &str) {
        let id: usize = self
            .item(value)
            .get_attribute(attr)
            .unwrap_or_else(|| panic!("{value} has {attr}"))
            .parse()
            .unwrap();
        events::dispatch_event(EventHandlerId(id));
    }

    fn focused_value(&self) -> Option<String> {
        self.root
            .active_element()
            .and_then(|a| a.parent_node())
            .and_then(|row| row.get_attribute("data-value"))
    }
}

fn values(range: std::ops::Range<usize>) -> Vec<String> {
    range.map(value_at).collect()
}

/// The `px` of a `name: <px>px` declaration in an inline style.
fn style_px(node: &NodeHandle, name: &str) -> Option<f32> {
    let style = node.get_attribute("style")?;
    style.split(';').find_map(|decl| {
        let (prop, value) = decl.split_once(':')?;
        (prop.trim() == name).then(|| value.trim().trim_end_matches("px").parse().ok())?
    })
}

fn elements(node: &NodeHandle) -> usize {
    let own = usize::from(node.node_type() == Some(1));
    own + node.children().iter().map(elements).sum::<usize>()
}

#[test]
fn a_thousand_open_rows_draw_only_the_rows_near_the_view() {
    let nested = mount(false, |t| t);
    assert_eq!(nested.rows().len(), 1000, "without it, every row is drawn");
    let windowed = mount(true, |t| t);
    assert_eq!(windowed.rows(), values(0..VIEW_ROWS + OVERSCAN));
    let (before, after) = (elements(&nested.root), elements(&windowed.root));
    eprintln!("elements for 1,000 open rows: nested {before}, windowed {after}");
    // About four elements a stock row (its box, its content, the spacer or
    // chevron, the label): 4,031 for every row, 156 for the window's 38 rows
    // and its own box, when this was written.
    assert!(before > 4000, "every row is drawn: {before}");
    assert!(
        after * 20 < before,
        "the window holds a twentieth of the elements at most: {after} of {before}"
    );
    // The box holding the rows is as tall as all of them.
    let window = find_by_class(&windowed.root, "rinch-tree__window").unwrap();
    assert_eq!(style_px(&window, "height"), Some(1000.0 * ROW));
}

#[test]
fn a_scroll_draws_the_rows_it_brings_into_view_at_their_places() {
    let m = mount(true, |t| t);
    m.scroll_to(500.0 * ROW + 5.0);
    assert_eq!(
        m.rows(),
        values(500 - OVERSCAN..500 + VIEW_ROWS + 1 + OVERSCAN)
    );
    for (row, index) in m.row_boxes().iter().zip(500 - OVERSCAN..) {
        assert_eq!(style_px(row, "top"), Some(index as f32 * ROW));
        assert_eq!(style_px(row, "height"), Some(ROW));
    }
    // To the end: the window stops at the last row.
    m.scroll_to(1000.0 * ROW);
    assert_eq!(m.rows(), values(1000 - OVERSCAN..1000));
}

#[test]
fn rows_carry_their_level_and_their_place_among_their_siblings() {
    let m = mount(true, |t| t);
    let folder = m.item("f0");
    assert_eq!(folder.get_attribute("aria-level").as_deref(), Some("1"));
    assert_eq!(folder.get_attribute("aria-posinset").as_deref(), Some("1"));
    assert_eq!(folder.get_attribute("aria-setsize").as_deref(), Some("10"));
    assert_eq!(
        folder.get_attribute("aria-expanded").as_deref(),
        Some("true")
    );
    let file = m.item("f0-4");
    assert_eq!(file.get_attribute("aria-level").as_deref(), Some("2"));
    assert_eq!(file.get_attribute("aria-posinset").as_deref(), Some("5"));
    assert_eq!(file.get_attribute("aria-setsize").as_deref(), Some("99"));
    // Flat rows: no group element owns them.
    assert!(find_by_class(&m.root, "rinch-tree__subtree").is_none());
}

#[test]
fn collapsing_a_row_moves_the_rows_below_it_without_drawing_them_again() {
    let m = mount(true, |t| Tree {
        keyboard: true,
        ..t
    });
    // The cursor row is drawn wherever it is: f1, the 101st row.
    m.state.controller.set_cursor("f1");
    rinch_core::reactive::flush_pending_effects();
    let f1 = m.row("f1");
    assert_eq!(style_px(&f1, "top"), Some(100.0 * ROW));
    m.state.controller.collapse("f0");
    rinch_core::reactive::flush_pending_effects();
    // f1 is the second row now: the same box, moved up.
    let f1_now = m.row("f1");
    assert_eq!(f1_now.node_id(), f1.node_id(), "the same box");
    assert_eq!(style_px(&f1_now, "top"), Some(ROW));
    assert_eq!(
        m.item("f1").get_attribute("aria-posinset").as_deref(),
        Some("2")
    );
    let window = find_by_class(&m.root, "rinch-tree__window").unwrap();
    assert_eq!(style_px(&window, "height"), Some(901.0 * ROW));
    let mut expected = vec!["f0".to_string(), "f1".to_string()];
    expected.extend((0..VIEW_ROWS + OVERSCAN - 2).map(|j| format!("f1-{j}")));
    assert_eq!(m.rows(), expected);
}

#[test]
fn a_kept_row_rewrites_its_place_among_its_siblings_when_they_change() {
    // The data from a signal: the first folder's first two files go.
    let source = rinch_core::reactive::Signal::new(data());
    let m = mount(true, |t| Tree {
        data_source: Some(Rc::new(move || source.get())),
        ..t
    });
    let file = m.row("f0-4");
    assert_eq!(
        m.item("f0-4").get_attribute("aria-posinset").as_deref(),
        Some("5")
    );
    assert_eq!(
        m.item("f0-4").get_attribute("aria-setsize").as_deref(),
        Some("99")
    );
    source.update(|d| {
        d[0].children.drain(0..2);
    });
    rinch_core::reactive::flush_pending_effects();
    // The same box, two rows up, third of 97 now.
    let now = m.row("f0-4");
    assert_eq!(now.node_id(), file.node_id(), "the row is kept");
    assert_eq!(style_px(&now, "top"), Some(3.0 * ROW));
    assert_eq!(
        m.item("f0-4").get_attribute("aria-posinset").as_deref(),
        Some("3")
    );
    assert_eq!(
        m.item("f0-4").get_attribute("aria-setsize").as_deref(),
        Some("97")
    );
    // f0-2, kept as well, is the first of them now.
    assert_eq!(
        m.item("f0-2").get_attribute("aria-posinset").as_deref(),
        Some("1")
    );
}

#[test]
fn guides_are_drawn_once_per_ancestor() {
    let m = mount(true, |t| Tree { guides: true, ..t });
    let guides = |value: &str| {
        let mut out = Vec::new();
        collect_by_class(&m.row(value), "rinch-tree__guide", &mut out);
        out.len()
    };
    assert_eq!(guides("f0"), 0);
    assert_eq!(guides("f0-0"), 1);
}

#[test]
fn a_key_that_moves_the_cursor_off_the_window_draws_its_row_and_gives_it_the_keyboard() {
    let m = mount(true, |t| Tree {
        keyboard: true,
        ..t
    });
    m.item("f0").focus();
    assert!(m.press("End"));
    assert_eq!(m.state.cursor.get().as_deref(), Some("f9-98"));
    assert_eq!(m.focused_value().as_deref(), Some("f9-98"));
    // Scrolled to the bottom: the last rows are drawn, the first are gone
    // (the cursor, the tree's Tab stop, is the last row now).
    let rows = m.rows();
    assert_eq!(rows.last().map(String::as_str), Some("f9-98"));
    assert!(!rows.contains(&"f0".to_string()));
    assert_eq!(
        m.item("f9-98").get_attribute("tabindex").as_deref(),
        Some("0")
    );
    // And back up a row: still drawn, still in view.
    assert!(m.press("ArrowUp"));
    assert_eq!(m.focused_value().as_deref(), Some("f9-97"));
    assert!(m.press("Home"));
    assert_eq!(m.focused_value().as_deref(), Some("f0"));
    assert_eq!(m.rows()[0], "f0");
}

#[test]
fn the_cursor_row_keeps_the_keyboard_when_it_is_scrolled_away() {
    let m = mount(true, |t| Tree {
        keyboard: true,
        ..t
    });
    m.item("f0-2").focus();
    assert!(m.press("ArrowDown"));
    assert_eq!(m.focused_value().as_deref(), Some("f0-3"));
    let item = m.item("f0-3");
    m.scroll_to(600.0 * ROW);
    // The window moved, and the cursor row is still there, still focused.
    let rows = m.rows();
    assert_eq!(rows[0], "f0-3");
    assert_eq!(rows[1], value_at(600 - OVERSCAN));
    assert_eq!(m.item("f0-3").node_id(), item.node_id());
    assert_eq!(m.focused_value().as_deref(), Some("f0-3"));
    // Keys still act from it.
    assert!(m.press("ArrowDown"));
    assert_eq!(m.focused_value().as_deref(), Some("f0-4"));
    // It was above the view: the view's top is its top now.
    assert_eq!(m.rows(), values(0..5 + VIEW_ROWS + OVERSCAN));
}

#[test]
fn a_drag_keeps_its_source_drawn_and_drops_on_a_row_scrolled_into_view() {
    let m = mount(true, |t| Tree {
        draggable: true,
        ..t
    });
    m.fire("f0-1", "data-ondragstart");
    // The drag scrolls the tree (its auto-scroll fires the tree's scroll).
    m.scroll_to(520.0 * ROW);
    let rows = m.rows();
    assert_eq!(rows[0], "f0-1", "the source stays drawn");
    assert!(rows.contains(&"f5-24".to_string()));
    // Over the top quarter of f5-24, a row that was not drawn at the start.
    set_click_context(ClickContext {
        mouse_x: 50.0,
        mouse_y: 2.0,
        element_x: 0.0,
        element_y: 0.0,
        element_width: 200.0,
        element_height: ROW,
        ..Default::default()
    });
    m.fire("f5-24", "data-ondragover");
    assert!(
        m.item("f5-24")
            .get_attribute("class")
            .unwrap()
            .contains("rinch-tree__node-content--drop-before"),
        "the drop is drawn on the row"
    );
    m.fire("f5-24", "data-ondrop");
    assert_eq!(
        m.drops.borrow().as_slice(),
        [TreeDrop {
            dragged: vec!["f0-1".into()],
            parent: Some("f5".into()),
            slot: TreeSlot::After("f5-23".into()),
            over: "f5-24".into(),
            zone: DropZone::Before,
        }]
    );
    // The drag is over: its source is no longer kept.
    assert!(!m.rows().contains(&"f0-1".to_string()));
}

#[test]
fn a_tree_without_state_or_without_the_prop_nests_its_rows() {
    let m = mount(false, |t| t);
    assert!(find_by_class(&m.root, "rinch-tree__subtree").is_some());
    assert!(find_by_class(&m.root, "rinch-tree__window").is_none());
    let m = mount(true, |t| Tree { tree: None, ..t });
    assert!(find_by_class(&m.root, "rinch-tree__window").is_none());
    assert_eq!(m.rows().len(), 1000);
}
