//! `virtual_list` follows its container's height through real layouts
//! (issue #4009): the rows in view are there after the frame that laid the
//! container out, resized it or showed it again, and only those are built.

use super::wheel_scroll_dispatch_tests::wheel;
use super::*;
use rinch_core::Signal;
use rinch_core::reactive::Effect;
use std::cell::Cell;

const ROW: f64 = 20.0;

struct List {
    app: RinchApp,
    /// The list's container; its parent, which gives it its height; and the
    /// box around that.
    list: NodeHandle,
    panel: NodeHandle,
    /// Every row built, in order, rebuilt ones again.
    built: Rc<RefCell<Vec<usize>>>,
    /// How often the list read its items.
    reads: Rc<Cell<usize>>,
    shown: Signal<bool>,
}

/// A list of 100,000 rows with no overscan, in `panel` styled `style`, inside
/// a branch that shows while `shown`.
fn mount(style: &'static str) -> List {
    let built = Rc::new(RefCell::new(Vec::new()));
    let reads = Rc::new(Cell::new(0));
    let nodes: Rc<RefCell<Option<(NodeHandle, NodeHandle)>>> = Rc::default();
    let shown = Signal::new(true);
    let (log, count, out) = (built.clone(), reads.clone(), nodes.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 300px; height: 600px; overflow-y: auto");
        let (log, count, out) = (log.clone(), count.clone(), out.clone());
        rinch_core::show_dom(
            scope,
            &root,
            move || shown.get(),
            move |scope: &mut RenderScope| {
                let panel = scope.create_element("div");
                panel.set_attribute("style", style);
                let (log, count) = (log.clone(), count.clone());
                let list = rinch_core::virtual_list(
                    scope,
                    ROW,
                    move || {
                        count.set(count.get() + 1);
                        (0..100_000).collect::<Vec<usize>>()
                    },
                    |i: &usize| *i,
                    0,
                    move |i: usize, scope: &mut RenderScope| {
                        log.borrow_mut().push(i);
                        let row = scope.create_element("div");
                        row.set_attribute("style", "height: 20px");
                        row.set_attribute("data-row", &i.to_string());
                        row
                    },
                );
                panel.append_child(&list);
                *out.borrow_mut() = Some((list, panel.clone()));
                panel
            },
            None::<fn(&mut RenderScope) -> NodeHandle>,
        );
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (list, panel) = nodes.borrow().clone().expect("captured at mount");
    List {
        app,
        list,
        panel,
        built,
        reads,
        shown,
    }
}

impl List {
    fn style(&mut self, style: &str) {
        self.panel.set_attribute("style", style);
        self.app.resolve_and_repaint(800.0, 600.0);
    }

    fn rows(&self) -> Vec<NodeHandle> {
        self.list.children()[1].children()
    }

    /// The first row in the DOM and the one after the last, which must be
    /// consecutive.
    fn range(&self) -> (usize, usize) {
        let rows: Vec<usize> = self
            .rows()
            .iter()
            .map(|r| r.get_attribute("data-row").unwrap().parse().unwrap())
            .collect();
        let (first, end) = (rows[0], rows[rows.len() - 1] + 1);
        assert_eq!(rows, (first..end).collect::<Vec<_>>(), "rows in order");
        (first, end)
    }
}

#[test]
fn a_taller_container_shows_its_rows_in_the_frame_that_resized_it() {
    let mut l = mount("height: 500px");
    assert_eq!(l.range(), (0, 25), "the first layout, past the first 20");

    let kept = l.rows()[0].node_id();
    l.built.borrow_mut().clear();
    l.style("height: 560px");
    assert_eq!(l.range(), (0, 28), "grown");
    assert_eq!(
        *l.built.borrow(),
        [25, 26, 27],
        "only the new rows are built"
    );
    assert_eq!(l.rows()[0].node_id(), kept);
    let last = l.rows()[27].bounding_rect().unwrap();
    assert_eq!((last.y, last.height), (540.0, 20.0), "and laid out");

    let reads = l.reads.get();
    l.style("height: 560px; width: 200px");
    l.style("height: 555px; width: 200px");
    assert_eq!(l.reads.get(), reads, "no row came or went: no pass");

    // Less room inside the same box (#4021).
    l.list
        .set_attribute("style", "overflow-y: auto; height: 100%; position: relative; box-sizing: border-box; border-top: 100px solid");
    l.app.resolve_and_repaint(800.0, 600.0);
    assert_eq!(l.list.bounding_rect().unwrap().height, 555.0);
    assert_eq!(l.range(), (0, 23), "a border");
    l.list.set_attribute(
        "style",
        "overflow-y: auto; height: 100%; position: relative",
    );

    // Sized by the window, resized with it.
    l.style("height: 50vh");
    assert_eq!(l.range(), (0, 15));
    l.app.resize_layout(800, 400);
    assert_eq!(l.range(), (0, 10));
}

#[test]
fn a_hidden_list_keeps_its_rows_and_fills_the_height_it_is_shown_at() {
    let mut l = mount("height: 200px");
    wheel(&mut l.app, (100.0, 100.0), 0.0, -400.0);
    l.app.resolve_and_repaint(800.0, 600.0);
    assert_eq!(l.range(), (20, 30));

    l.built.borrow_mut().clear();
    l.style("height: 200px; display: none");
    assert_eq!(l.range(), (20, 30), "hidden: the rows it had");
    l.style("height: 0px");
    assert_eq!(l.range(), (20, 30), "no height: the same");
    l.style("height: 300px");
    let top = (l.list.scroll_top() / ROW) as usize;
    assert_eq!(l.range(), (top, top + 15), "shown again, taller");

    // Never shown: the default rows, not the whole list.
    let l = mount("display: none");
    assert_eq!(l.range(), (0, 20));
}

/// A container as tall as the whole list scrolls nothing itself: the rows are
/// those inside the window, and follow the scroller around it.
#[test]
fn a_list_sized_by_its_content_builds_the_rows_inside_the_window() {
    let mut l = mount("");
    assert_eq!(l.list.client_height(), 100_000.0 * ROW, "the whole list");
    assert_eq!(l.range(), (0, 30));
    l.app.resolve_and_repaint(800.0, 600.0);
    assert_eq!(l.built.borrow().len(), 30, "settled");

    wheel(&mut l.app, (100.0, 100.0), 0.0, -4000.0);
    l.app.resolve_and_repaint(800.0, 600.0);
    assert_eq!(l.range(), (200, 230));
    assert_eq!(l.built.borrow().len(), 60);
}

/// What hears the new size may take the list away.
#[test]
fn a_resize_may_drop_the_list() {
    let mut l = mount("height: 100px");
    let (bounds, shown) = (l.panel.bounds_signal(), l.shown);
    let _hide = Effect::new(move || {
        if bounds.get().height > 300.0 {
            shown.set(false);
        }
    });
    l.style("height: 400px");
    assert!(l.list.bounding_rect().is_none(), "the branch went");
    let built = l.built.borrow().len();
    l.app.resize_layout(800, 300);
    l.app.resolve_and_repaint(800.0, 300.0);
    assert_eq!(l.built.borrow().len(), built, "nothing follows it any more");
}
