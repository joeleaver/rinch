//! A windowed `Tree` (`virtualize`) laid out and painted for real: only the
//! rows near its view are in the document, a wheel over it draws the rows it
//! brings in at the places the full list would have them, a key that moves
//! the cursor off the window scrolls the tree to it, and the stock row height
//! the window assumes is the height a stock nested row lays out at.

use super::*;

use rinch_components::{Tree, TreeNodeData, UseTreeOptions, UseTreeReturn};
use rinch_core::Component;
use rinch_platform::{KeyCode, KeyRepeat, Modifiers};

const VIEWPORT: (f32, f32) = (800.0, 600.0);
const WINDOW: (u32, u32) = (800, 600);
/// The tree's own box: 400px tall, at the top of the page.
const TREE_HEIGHT: f32 = 400.0;
const X: f32 = 100.0;

/// Ten folders of 99 files each, all open: 1,000 rows.
fn data() -> Vec<TreeNodeData> {
    (0..10)
        .map(|f| {
            TreeNodeData::new(format!("f{f}"), format!("Folder {f}")).with_children(
                (0..99)
                    .map(|i| TreeNodeData::new(format!("f{f}-{i}"), format!("File {f}-{i}")))
                    .collect(),
            )
        })
        .collect()
}

struct Fixture {
    app: RinchApp,
    state: UseTreeReturn,
    tree: u64,
}

/// The 1,000-row tree, windowed or not, with the keyboard on, styled by the
/// stock theme and component sheets.
fn fixture(virtualize: bool) -> Fixture {
    let state = UseTreeReturn::new(UseTreeOptions {
        initial_expanded: (0..10).map(|f| format!("f{f}")).collect(),
        ..Default::default()
    });
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let tree = Tree {
            data: data(),
            tree: Some(state),
            keyboard: true,
            select_on_click: true,
            cursor_delay_ms: 0,
            virtualize,
            ..Default::default()
        }
        .render(scope, &[]);
        tree.set_style("height", &format!("{TREE_HEIGHT}px"));
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 300px");
        root.append_child(&tree);
        root
    });
    app.mount_component(VIEWPORT.0, VIEWPORT.1);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    // The first layout measures the view; the window it draws follows.
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    let tree = find(&app, |n| has_class(n, "rinch-tree")).expect("the tree");
    Fixture { app, state, tree }
}

fn has_class(n: &rinch_dom::Node, class: &str) -> bool {
    n.attributes
        .get("class")
        .is_some_and(|c| c.split_whitespace().any(|one| one == class))
}

fn find(app: &RinchApp, pred: impl Fn(&rinch_dom::Node) -> bool) -> Option<u64> {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree.nodes.iter().find(|(_, n)| pred(n)).map(|(id, _)| id)
}

/// The content box (the row) of `value`, if it is in the document.
fn row(app: &RinchApp, value: &str) -> Option<u64> {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let (wrapper, _) = d
        .tree
        .nodes
        .iter()
        .find(|(_, n)| n.attributes.get("data-value").map(String::as_str) == Some(value))?;
    d.tree.nodes[wrapper]
        .children
        .iter()
        .copied()
        .find(|&c| has_class(&d.tree.nodes[c], "rinch-tree__node-content"))
}

/// The values of the rows in the document, top to bottom as painted.
fn drawn(app: &RinchApp) -> Vec<String> {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let mut rows: Vec<(f32, String)> = d
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| has_class(n, "rinch-tree__node"))
        .map(|(id, n)| {
            let (_, y, _, _) = hit_testing::painted_element_box(&d.tree, id);
            (
                y,
                n.attributes.get("data-value").cloned().unwrap_or_default(),
            )
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, v)| v).collect()
}

fn element_count(app: &RinchApp) -> usize {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree
        .nodes
        .iter()
        .filter(|(_, n)| matches!(n.kind, rinch_dom::NodeKind::Element(_)))
        .count()
}

fn painted_box(app: &RinchApp, id: u64) -> (f32, f32, f32, f32) {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    hit_testing::painted_element_box(&d.tree, id)
}

fn scroll_top(app: &RinchApp, id: u64) -> f64 {
    app.doc.as_ref().unwrap().borrow().tree.nodes[id]
        .scroll_offset
        .1
}

fn send(f: &mut Fixture, event: PlatformEvent) {
    f.app.handle_event(event, WINDOW, 1.0);
    f.app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
}

fn click(f: &mut Fixture, (x, y): (f32, f32)) {
    for event in [
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        },
    ] {
        send(f, event);
    }
}

fn press(f: &mut Fixture, key: KeyCode) {
    send(
        f,
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: None,
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Unknown,
        },
    );
}

#[test]
fn a_thousand_open_rows_put_only_the_rows_near_the_view_in_the_document() {
    let nested = fixture(false);
    let windowed = fixture(true);
    let (before, after) = (element_count(&nested.app), element_count(&windowed.app));
    eprintln!("elements, 1,000 open rows: nested {before}, windowed {after}");
    assert!(
        before > 4000,
        "every row is in the nested document: {before}"
    );
    assert!(
        after * 15 < before,
        "the windowed tree holds a small part of them: {after} of {before}"
    );
    // 400px of rows and the overscan either side, plus the Tab stop.
    let rows = drawn(&windowed.app);
    let row_height = Tree::default().row_height;
    let in_view = (TREE_HEIGHT / row_height).ceil() as usize;
    assert_eq!(rows.len(), in_view + 8, "{rows:?}");
    assert_eq!(rows.first().map(String::as_str), Some("f0"));
}

#[test]
fn the_stock_row_height_is_the_height_a_stock_row_lays_out_at() {
    let nested = fixture(false);
    let windowed = fixture(true);
    let row_height = Tree::default().row_height;
    for value in ["f0", "f0-0", "f0-1", "f0-2", "f0-5"] {
        let (x, y, w, h) = painted_box(&nested.app, row(&nested.app, value).unwrap());
        let (vx, vy, vw, vh) = painted_box(&windowed.app, row(&windowed.app, value).unwrap());
        // Layout rounds each edge to a whole pixel, so a 41.7px row is 42px
        // or 41px tall depending on where it starts.
        assert!(
            (h - row_height).abs() < 1.0,
            "{value}: a nested row lays out {h}px tall, the window assumes {row_height}px"
        );
        assert!(
            (x - vx).abs() < 0.01
                && (y - vy).abs() < 0.01
                && (w - vw).abs() < 0.01
                && (h - vh).abs() < 0.01,
            "{value}: nested ({x},{y},{w},{h}), windowed ({vx},{vy},{vw},{vh})"
        );
    }
}

#[test]
fn a_wheel_over_the_tree_draws_the_rows_it_brings_into_view() {
    let mut f = fixture(true);
    let row_height = Tree::default().row_height;
    assert!(row(&f.app, "f2").is_none(), "far below the view");
    // Scroll to the row f2 (row 200: f0 and its 99 files, f1 and its 99).
    let target = 200.0 * row_height;
    let mut scrolled = 0.0;
    while scrolled < target {
        let step = (target - scrolled).min(TREE_HEIGHT);
        send(
            &mut f,
            PlatformEvent::MouseWheel {
                x: X,
                y: 200.0,
                delta_x: 0.0,
                delta_y: -f64::from(step),
            },
        );
        scrolled += step;
    }
    assert!(
        (scroll_top(&f.app, f.tree) - target as f64).abs() < 0.5,
        "scrolled {} of {target}",
        scroll_top(&f.app, f.tree)
    );
    let id = row(&f.app, "f2").expect("the row scrolled to is drawn");
    let (_, y, _, _) = painted_box(&f.app, id);
    let (_, tree_y, _, _) = painted_box(&f.app, f.tree);
    assert!(
        (y - tree_y).abs() < 0.5,
        "at the top of the view: row at {y}, tree at {tree_y}"
    );
    let rows = drawn(&f.app);
    assert!(
        !rows.iter().any(|v| v == "f0-50"),
        "rows scrolled far away are gone"
    );
    assert!(rows.len() < 40, "{}", rows.len());
}

/// A timer backend the test fires by hand: a windowed tree whose cursor
/// moves to a row not drawn yet focuses it in a zero-delay timeout, once
/// the row is drawn (`keyboard.rs::follow_focus`).
mod timers {
    use std::cell::RefCell;
    thread_local! {
        static SCHEDULED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    }
    pub fn manual(id: u64, _delay_ms: u32) {
        SCHEDULED.with(|s| s.borrow_mut().push(id));
    }
    /// Fire every armed timer (and any they arm).
    pub fn fire() {
        for _ in 0..4 {
            let armed: Vec<u64> = SCHEDULED.with(|s| std::mem::take(&mut *s.borrow_mut()));
            for id in armed {
                rinch_core::fire_timeout(id);
            }
        }
    }
}

fn settle(f: &mut Fixture) {
    timers::fire();
    send(f, PlatformEvent::AboutToWait);
}

#[test]
fn end_scrolls_the_tree_to_its_last_row_and_gives_it_the_keyboard() {
    let _guard = crate::app::timer_backend_lock();
    rinch_core::set_timer_backend(timers::manual);
    let mut f = fixture(true);
    // A leaf: a click on a folder would also close it (`expand_on_click`).
    let first = row(&f.app, "f0-0").unwrap();
    let at = painted_box(&f.app, first);
    click(&mut f, (at.0 + at.2 / 2.0, at.1 + at.3 / 2.0));
    assert_eq!(f.state.cursor.get().as_deref(), Some("f0-0"));

    press(&mut f, KeyCode::End);
    settle(&mut f);
    assert_eq!(f.state.cursor.get().as_deref(), Some("f9-98"));
    let last = row(&f.app, "f9-98").expect("the last row is drawn");
    let (_, y, _, h) = painted_box(&f.app, last);
    let (_, tree_y, _, tree_h) = painted_box(&f.app, f.tree);
    assert!(
        y >= tree_y - 0.5 && y + h <= tree_y + tree_h + 0.5,
        "the last row is in view: ({y},{h}) in ({tree_y},{tree_h})"
    );
    assert_eq!(
        match f.app.focus_target {
            FocusTarget::Node(id) | FocusTarget::Input(id) => Some(id),
            _ => None,
        },
        Some(last),
        "and it has the keyboard"
    );
    // Home goes back up, drawing the first rows again.
    press(&mut f, KeyCode::Home);
    settle(&mut f);
    assert_eq!(f.state.cursor.get().as_deref(), Some("f0"));
    assert_eq!(scroll_top(&f.app, f.tree), 0.0);
    assert!(row(&f.app, "f0-3").is_some(), "{:?}", drawn(&f.app));
}
