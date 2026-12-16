//! Fixtures from the review of PR #1589 (Tree drop places). Each test pins a
//! finding of the review; the ones marked FINDING failed at the PR's first
//! head.

use super::*;
use std::cell::RefCell;
use std::collections::HashSet;

use rinch_components::{
    AcceptsChildren, DropVerdict, DropZone, Tree, TreeDrop, TreeNodeData, TreeSlot, UseTreeOptions,
    UseTreeReturn,
};
use rinch_core::Component;
use rinch_core::element::ValueCallback;

const VP: (f32, f32) = (800.0, 600.0);

type Offers = Rc<RefCell<Vec<Option<(TreeDrop, DropVerdict)>>>>;

fn mount(data: Vec<TreeNodeData>, open: &[&str], indent: Option<f32>, offers: Offers) -> RinchApp {
    mount_accepting(data, open, indent, None, offers)
}

fn mount_accepting(
    data: Vec<TreeNodeData>,
    open: &[&str],
    indent: Option<f32>,
    accepts_children: Option<AcceptsChildren>,
    offers: Offers,
) -> RinchApp {
    let open: HashSet<String> = open.iter().map(|s| s.to_string()).collect();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let o = offers.clone();
        let tree = Tree {
            data,
            tree: Some(UseTreeReturn::new(UseTreeOptions {
                initial_expanded: open,
                ..Default::default()
            })),
            indent,
            accepts_children: accepts_children.clone(),
            draggable: true,
            ondropchange: Some(ValueCallback::new(move |offer| o.borrow_mut().push(offer))),
            ..Default::default()
        }
        .render(scope, &[]);
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 300px");
        root.append_child(&tree);
        root
    });
    app.mount_component(VP.0, VP.1);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VP.0, VP.1);
    app
}

fn send(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, (VP.0 as u32, VP.1 as u32), 1.0);
    app.resolve_and_repaint(VP.0, VP.1);
}

fn has_class(n: &rinch_dom::Node, class: &str) -> bool {
    n.attributes()
        .get("class")
        .is_some_and(|c| c.split_whitespace().any(|one| one == class))
}

fn row_box(app: &RinchApp, value: &str) -> (f32, f32, f32, f32) {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let li = d
        .tree
        .nodes
        .iter()
        .find(|(_, n)| n.attributes().get("data-value") == Some(value))
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("no row {value}"));
    let content = d.tree.nodes[li]
        .children
        .iter()
        .copied()
        .find(|&c| has_class(&d.tree.nodes[c], "rinch-tree__node-content"))
        .unwrap();
    hit_testing::painted_element_box(&d.tree, content)
}

fn at(app: &RinchApp, value: &str, x: f32, fraction: f32) -> (f32, f32) {
    let (bx, by, _, h) = row_box(app, value);
    (bx + x, by + h * fraction)
}

fn start(app: &mut RinchApp, from: &str) {
    let (x, y) = at(app, from, 120.0, 0.5);
    send(
        app,
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
    );
    send(
        app,
        PlatformEvent::MouseMove {
            x: x + 20.0,
            y: y + 1.0,
        },
    );
    assert!(
        app.active_dnd.is_some(),
        "positive control: the drag went live"
    );
}

fn move_to(app: &mut RinchApp, value: &str, x: f32, fraction: f32) {
    let (x, y) = at(app, value, x, fraction);
    send(app, PlatformEvent::MouseMove { x, y });
}

/// FINDING 1. An expanded row that is the last of its group cannot be dragged
/// out of the group when nothing follows it: its own bottom edge is
/// "first inside itself" (refused as a cycle) and every row under it offers
/// nothing.
///
/// x (open)
/// ├ x1
/// └ y (open)   <- dragged
///   └ z
#[test]
fn an_expanded_last_row_outdents_over_its_own_bottom_edge() {
    let offers: Offers = Rc::default();
    let data = vec![TreeNodeData::new("x", "Ex").with_children(vec![
        TreeNodeData::new("x1", "Ex one"),
        TreeNodeData::new("y", "Why").with_child(TreeNodeData::new("z", "Zed")),
    ])];
    let mut app = mount(data, &["x", "y"], Some(20.0), offers.clone());
    start(&mut app, "y");
    move_to(&mut app, "y", 2.0, 0.9);
    let got = offers.borrow().last().cloned().flatten();
    let (drop, verdict) = got.expect("an offer over y's own bottom edge");
    assert_eq!(
        (drop.parent.clone(), drop.slot.clone(), verdict),
        (None, TreeSlot::After("x".into()), DropVerdict::Allowed),
        "y's bottom edge at column 0 should move y out of x, after it"
    );
}

/// FINDING 2. Without `indent` the pointer column is never read, so when the
/// last root row is expanded no place offers "last at the top level".
///
/// a
/// c (open)
/// └ c1
#[test]
fn without_indent_the_end_of_the_top_level_is_reachable() {
    let offers: Offers = Rc::default();
    let data = vec![
        TreeNodeData::new("a", "Ay"),
        TreeNodeData::new("c", "Cee").with_child(TreeNodeData::new("c1", "Cee one")),
    ];
    let mut app = mount(data, &["c"], None, offers.clone());
    start(&mut app, "a");
    for value in ["a", "c", "c1"] {
        for x in [1.0, 8.0, 120.0] {
            for f in [0.05, 0.5, 0.95] {
                move_to(&mut app, value, x, f);
            }
        }
    }
    let seen: Vec<_> = offers
        .borrow()
        .iter()
        .flatten()
        .map(|(d, _)| (d.parent.clone(), d.slot.clone()))
        .collect();
    assert!(!seen.is_empty(), "positive control: offers were made");
    assert!(
        seen.iter()
            .any(|(p, s)| p.is_none() && *s == TreeSlot::After("c".into())),
        "no place offers the end of the top level: {seen:?}"
    );
}

/// FINDING 3. Moving from one row straight onto the next reports `None` in
/// between (the leave of the old row runs before the over of the new one),
/// so an app announcing the offer hears "nothing" at every row crossing.
#[test]
fn crossing_between_adjacent_rows_reports_no_none_in_between() {
    let offers: Offers = Rc::default();
    let data = vec![
        TreeNodeData::new("p", "Pea"),
        TreeNodeData::new("q", "Cue"),
        TreeNodeData::new("r", "Arr"),
    ];
    let mut app = mount(data, &[], Some(20.0), offers.clone());
    start(&mut app, "p");
    move_to(&mut app, "q", 120.0, 0.9);
    let mark = offers.borrow().len();
    assert!(
        offers.borrow().last().cloned().flatten().is_some(),
        "positive control: an offer over q"
    );
    move_to(&mut app, "r", 120.0, 0.1);
    let after: Vec<_> = offers.borrow()[mark..].to_vec();
    assert!(
        after.last().cloned().flatten().is_some(),
        "positive control: an offer over r"
    );
    assert!(
        after.iter().all(|o| o.is_some()),
        "a None was reported between two rows: {after:?}"
    );
}

/// The other half of finding 3: a pointer that leaves the rows for somewhere
/// that is no row of the tree is reported as `None` in that same move.
#[test]
fn leaving_the_rows_reports_none_in_the_same_move() {
    let offers: Offers = Rc::default();
    let data = vec![TreeNodeData::new("p", "Pea"), TreeNodeData::new("q", "Cue")];
    let mut app = mount(data, &[], Some(20.0), offers.clone());
    start(&mut app, "p");
    move_to(&mut app, "q", 120.0, 0.9);
    assert!(
        offers.borrow().last().cloned().flatten().is_some(),
        "positive control: an offer over q"
    );
    // Well right of the 300px-wide tree.
    let (_, y) = at(&app, "q", 0.0, 0.5);
    send(&mut app, PlatformEvent::MouseMove { x: 600.0, y });
    assert_eq!(
        offers.borrow().last().cloned(),
        Some(None),
        "the app was not told the drop went"
    );
}

/// FINDING 4 (claim): "Nothing changes for a Tree that does not set
/// `draggable`". Every row is now `position: relative`, draggable or not.
#[test]
fn a_plain_tree_row_is_not_positioned() {
    let offers: Offers = Rc::default();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let _ = &offers;
        let tree = Tree {
            data: vec![TreeNodeData::new("a", "Ay"), TreeNodeData::new("b", "Bee")],
            tree: Some(UseTreeReturn::new(UseTreeOptions::default())),
            ..Default::default()
        }
        .render(scope, &[]);
        let root = scope.create_element("div");
        root.append_child(&tree);
        root
    });
    app.mount_component(VP.0, VP.1);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VP.0, VP.1);
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let rows: Vec<_> = d
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| has_class(n, "rinch-tree__node-content"))
        .collect();
    assert_eq!(rows.len(), 2, "positive control");
    for (_, n) in rows {
        assert_eq!(
            format!("{:?}", n.computed_style.position),
            "Static",
            "a non-draggable tree's row became positioned"
        );
    }
}

/// A tree that does not drag costs what it cost before drops existed: its
/// rows are not positioned, so a scroll clips nothing more. Measured on
/// main (e7314860) as the same scroller with the unscoped
/// `position: relative` row rule removed; with that rule every row became
/// positioned and the second wheel notch's clip masks grew from 245,640 px to
/// 367,044 px. A draggable tree's rows are positioned and pay it (the
/// positive control).
#[cfg(software_shell)]
#[test]
fn a_plain_tree_scrolls_at_mains_cost_and_a_draggable_one_pays_for_its_rows() {
    use super::perf_expect::*;
    use rinch_dom::perf::{Counter, FrameStats};
    let mut notches = Vec::new();
    for draggable in [false, true] {
        let mut app = new_app(move |scope: &mut RenderScope| {
            let data: Vec<TreeNodeData> = (0..1000)
                .map(|i| TreeNodeData::new(format!("v{i}"), format!("row {i}")))
                .collect();
            let tree = Tree {
                data,
                tree: Some(UseTreeReturn::new(UseTreeOptions::default())),
                draggable,
                ..Default::default()
            }
            .render(scope, &[]);
            let root = scope.create_element("div");
            root.set_attribute(
                "style",
                "width: 300px; height: 400px; overflow-y: auto; font-family: sans-serif; line-height: 20px",
            );
            root.append_child(&tree);
            root
        });
        app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
        {
            let doc = app.doc.as_ref().unwrap();
            let mut d = doc.borrow_mut();
            d.load_css(&rinch_theme::generate_theme_css(
                &rinch_theme::Theme::default(),
            ));
            d.load_css(&rinch_components::generate_component_css());
            d.recompute_all_styles_full();
        }
        settle(&mut app);
        let wheel = |app: &mut RinchApp| {
            app.handle_event(
                PlatformEvent::MouseWheel {
                    x: 50.0,
                    y: 100.0,
                    delta_x: 0.0,
                    delta_y: -100.0,
                },
                SIZE,
                1.0,
            );
        };
        interaction(&mut app, wheel);
        let notch = interaction(&mut app, wheel);
        notches.push(notch);
    }
    // Clips pushed: their masks are full masks with no bytes in both trees
    // (#3660), so the count is what differs.
    let px = |f: &FrameStats| f.get(Counter::ClipMasks);
    // The whole frame, as on main, but for the rows the notch brings into
    // view: layout shaped them out of view, so they were evicted
    // (`text_residency`) and the paint that first draws them shapes them
    // again — as in `perf_regression_tests`' "wheel scroll, 500 rows". Its
    // clips are whole-pixel rects, full masks with no bytes (#3660;
    // `ClipMaskPx` 245640 before).
    expect_frame(
        "a plain tree's second wheel notch",
        &notches[0],
        &[
            (Counter::TextLayoutsRestored, 2),
            (Counter::LayoutResolves, 1),
            (Counter::LayoutSkippedPaintOnly, 1),
            (Counter::PaintFrames, 1),
            (Counter::RepaintPartial, 1),
            (Counter::DamageRects, 1),
            (Counter::RepaintedPx, 122816),
            (Counter::SurfacePx, 480000),
            (Counter::PaintNodesVisited, 45),
            (Counter::StackingOrderBuilds, 2),
            (Counter::GlyphAtlasHits, 53),
            (Counter::GlyphAtlasMisses, 2),
            (Counter::ClipMasks, 2),
            (Counter::HitTests, 1),
            (Counter::HitTestNodesVisited, 5),
        ],
    );
    assert!(
        px(&notches[1]) > px(&notches[0]),
        "positive control: a draggable tree's positioned rows push more clips ({} vs {})",
        px(&notches[1]),
        px(&notches[0])
    );
}

/// Kills M8 (the shape is not rebuilt when the data changes mid-drag): a row
/// that arrives during a drag (children loaded after a hover-to-expand, the
/// case the PR names) is a drop target like any other.
#[test]
fn a_row_that_arrives_mid_drag_offers_drops() {
    let data = rinch_core::Signal::new(vec![
        TreeNodeData::new("x", "Ex"),
        TreeNodeData::new("y", "Why"),
    ]);
    let offers: Offers = Rc::default();
    let o = offers.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let o = o.clone();
        let tree = Tree {
            tree: Some(UseTreeReturn::new(UseTreeOptions {
                initial_expanded: ["y".to_string()].into_iter().collect(),
                ..Default::default()
            })),
            data_source: Some(Rc::new(move || data.get())),
            indent: Some(20.0),
            draggable: true,
            ondropchange: Some(ValueCallback::new(move |offer| o.borrow_mut().push(offer))),
            ..Default::default()
        }
        .render(scope, &[]);
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 300px");
        root.append_child(&tree);
        root
    });
    app.mount_component(VP.0, VP.1);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VP.0, VP.1);
    start(&mut app, "x");
    move_to(&mut app, "y", 120.0, 0.5);
    data.set(vec![
        TreeNodeData::new("x", "Ex"),
        TreeNodeData::new("y", "Why").with_child(TreeNodeData::new("y1", "Child")),
    ]);
    app.resolve_and_repaint(VP.0, VP.1);
    move_to(&mut app, "y1", 120.0, 0.5);
    let got = offers.borrow().last().cloned().flatten();
    let (drop, _) = got.expect("an offer over the row that arrived mid-drag");
    assert_eq!(
        (drop.over.as_str(), drop.parent.as_deref()),
        ("y1", Some("y1"))
    );
}

mod hover_expand {
    //! Kills M9: resting inside a collapsed row with children expands it.
    //! Uses a manual timer backend, under the crate's timer-backend lock.
    use super::*;

    thread_local! {
        static SCHEDULED: RefCell<Vec<(u64, u32)>> = const { RefCell::new(Vec::new()) };
    }
    fn manual(id: u64, delay_ms: u32) {
        SCHEDULED.with(|s| s.borrow_mut().push((id, delay_ms)));
    }

    #[test]
    fn resting_inside_a_collapsed_row_expands_it() {
        let _guard = crate::app::tests::timer_backend_lock();
        rinch_core::set_timer_backend(manual);
        let state_out: Rc<RefCell<Option<UseTreeReturn>>> = Rc::default();
        let s_out = state_out.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let state = UseTreeReturn::new(UseTreeOptions::default());
            *s_out.borrow_mut() = Some(state);
            let tree = Tree {
                data: vec![
                    TreeNodeData::new("x", "Ex"),
                    TreeNodeData::new("y", "Why").with_child(TreeNodeData::new("y1", "Child")),
                ],
                tree: Some(state),
                draggable: true,
                hover_expand_ms: 321,
                ..Default::default()
            }
            .render(scope, &[]);
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 300px");
            root.append_child(&tree);
            root
        });
        app.mount_component(VP.0, VP.1);
        {
            let doc = app.doc.as_ref().unwrap();
            let mut d = doc.borrow_mut();
            d.load_css(&rinch_components::generate_component_css());
            d.recompute_all_styles_full();
        }
        app.resolve_and_repaint(VP.0, VP.1);
        let state = state_out.borrow().unwrap();
        SCHEDULED.with(|s| s.borrow_mut().clear());
        start(&mut app, "x");
        move_to(&mut app, "y", 120.0, 0.5);
        let armed: Vec<(u64, u32)> = SCHEDULED.with(|s| std::mem::take(&mut *s.borrow_mut()));
        assert_eq!(
            armed.iter().filter(|(_, ms)| *ms == 321).count(),
            1,
            "one hover timer armed: {armed:?}"
        );
        assert!(
            !state.expanded.get().contains("y"),
            "not expanded before the deadline"
        );
        for (id, _) in armed {
            rinch_core::fire_timeout(id);
        }
        assert!(
            state.expanded.get().contains("y"),
            "expanded at the deadline"
        );
    }
}

/// `accepts_children`: a row that takes no children has only before and
/// after, half each; a row that does keeps its middle "inside".
#[test]
fn a_row_that_takes_no_children_offers_no_inside() {
    let offers: Offers = Rc::default();
    let data = vec![
        TreeNodeData::new("dir", "Folder"),
        TreeNodeData::new("file", "File"),
        TreeNodeData::new("last", "Last"),
    ];
    let accepts: AcceptsChildren = Rc::new(|node: &TreeNodeData| node.value == "dir");
    let mut app = mount_accepting(data, &[], Some(20.0), Some(accepts), offers.clone());
    start(&mut app, "last");
    let offer_at = |app: &mut RinchApp, value: &str, f: f32| {
        move_to(app, value, 120.0, f);
        let got = offers.borrow().last().cloned().flatten();
        let (drop, _) = got.expect("an offer");
        (drop.zone, drop.parent, drop.slot)
    };
    assert_eq!(
        offer_at(&mut app, "dir", 0.5),
        (DropZone::Inside, Some("dir".into()), TreeSlot::Last),
        "positive control: a row that takes children has an inside"
    );
    assert_eq!(
        offer_at(&mut app, "file", 0.4),
        (DropZone::Before, None, TreeSlot::After("dir".into()))
    );
    assert_eq!(
        offer_at(&mut app, "file", 0.6),
        (DropZone::After, None, TreeSlot::After("file".into()))
    );
}
