//! A windowed tree's own state on `MockDomDocument`: what it keeps of the
//! rows that leave the window, and the row height it takes from its prop.
//! The DOM-facing behaviour is in `tests/it/tree_virtual.rs`.

use super::*;
use rinch_core::dom::mock::MockDomDocument;
use rinch_core::dom::traits::DomTree;
use rinch_core::events::{self, EventHandlerId, ScrollEvent};
use rinch_core::reactive::flush_pending_effects;

const ROW: f32 = 20.0;
const OVERSCAN: usize = 8;

/// Ten folders of 99 files, all open: 1,000 rows.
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

struct Mounted {
    _doc: Rc<RefCell<MockDomDocument>>,
    _scope: RenderScope,
    root: NodeHandle,
    config: Rc<TreeConfig>,
}

fn mount(row_height: f32) -> Mounted {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let data = data();
    let state = UseTreeReturn::new(UseTreeOptions {
        initial_expanded: get_tree_expanded_state(&data, &["*"]),
        ..Default::default()
    });
    let tree = Tree {
        data,
        tree: Some(state),
        keyboard: true,
        draggable: true,
        virtualize: true,
        row_height,
        overscan: OVERSCAN,
        ..Default::default()
    };
    let config = tree.config();
    let root = tree.render_with(&mut scope, config.clone());
    scope.parent().append_child(&root);
    Mounted {
        _doc: doc,
        _scope: scope,
        root,
        config,
    }
}

impl Mounted {
    fn scroll_to(&self, top: f32) {
        let id: usize = self
            .root
            .get_attribute("data-onscroll")
            .expect("a windowed tree hears its scroll")
            .parse()
            .unwrap();
        assert!(events::dispatch_scroll_event(
            EventHandlerId(id),
            ScrollEvent::new(f64::from(top), 0.0)
        ));
        flush_pending_effects();
    }

    fn drawn(&self) -> usize {
        fn count(node: &NodeHandle) -> usize {
            let own = node
                .get_attribute("class")
                .is_some_and(|c| c.split_whitespace().any(|c| c == "rinch-tree__node"));
            usize::from(own) + node.children().iter().map(count).sum::<usize>()
        }
        count(&self.root)
    }

    fn virt(&self) -> &VirtualState {
        self.config.virt.as_ref().expect("a windowed tree")
    }
}

#[test]
fn rows_that_leave_the_window_are_disposed() {
    let m = mount(ROW);
    // The unmeasured view, the overscan below it; nothing above row 0.
    let first = UNMEASURED_VIEW_ROWS + OVERSCAN;
    assert_eq!(m.drawn(), first);
    assert_eq!(m.config.drag.rows.borrow().len(), first);
    // The whole list, a view at a time: at most a view and the overscan on
    // both sides, and the pinned Tab stop (row 0), are ever held.
    let bound = UNMEASURED_VIEW_ROWS + 1 + 2 * OVERSCAN + 1;
    let mut top = 0.0;
    while top < 1000.0 * ROW {
        m.scroll_to(top);
        let (drawn, kept) = (m.drawn(), m.config.drag.rows.borrow().len());
        assert!(drawn <= bound, "at {top}: {drawn} rows in the DOM");
        assert_eq!(kept, drawn, "at {top}: the drag map holds the rows drawn");
        top += UNMEASURED_VIEW_ROWS as f32 * ROW;
    }
    // At the end: the last rows, and the Tab stop.
    m.scroll_to(1000.0 * ROW);
    assert_eq!(m.drawn(), OVERSCAN + 1);
    let rows = m.config.drag.rows.borrow();
    assert!(rows.contains_key("f0"), "the Tab stop stays drawn");
    assert!(rows.contains_key("f9-98"));
    assert!(!rows.contains_key("f0-0"), "rows scrolled away are gone");
}

#[test]
fn a_row_height_of_no_size_is_taken_as_the_default() {
    for bad in [0.0, -5.0, 0.5, f32::NAN, f32::INFINITY] {
        let m = mount(bad);
        assert_eq!(m.virt().row_height, DEFAULT_ROW_HEIGHT, "{bad}");
        // Placed one under another, not all at the top: only a window's
        // worth is drawn.
        assert_eq!(m.drawn(), UNMEASURED_VIEW_ROWS + OVERSCAN, "{bad}");
    }
    assert_eq!(mount(1.0).virt().row_height, 1.0);
    assert_eq!(mount(ROW).virt().row_height, ROW);
}
