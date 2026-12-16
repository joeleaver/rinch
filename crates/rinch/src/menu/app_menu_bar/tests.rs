use super::{MENU_BAR_HEIGHT, render_inline_overlay, render_menu_items_inline};
use crate::menu::{Menu, MenuItem};
use rinch_core::dom::{DomContent, DomDocument, DomTree, RenderScope};
use rinch_core::reactive::Signal;
use rinch_dom::RinchDocument;
use std::cell::RefCell;
use std::rc::Rc;

/// The bar reserves `MENU_BAR_HEIGHT` of space with `padding-top`, but its
/// own height is intrinsic — so if the stylesheet renders it any taller,
/// content silently sits underneath it. It used to: the label inherited
/// `line-height` from `body` (1.55) and the bar came out ~31px against 28px
/// of reserved space. The label now pins `line-height`, making the two
/// agree by construction. This asserts they still do.
/// #2208 review: under `ComponentStyles::Off` and `Layered` the menu bar
/// keeps its own rules (rinch's chrome, not a component), so it still
/// measures the space the shell reserves for it.
#[test]
fn menu_bar_is_menu_bar_height_under_every_component_styles() {
    use rinch_core::ComponentStyles;
    for mode in [
        ComponentStyles::Unlayered,
        ComponentStyles::Layered,
        ComponentStyles::Off,
    ] {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let style = doc.create_element("style");
        let css = doc.create_text(&rinch_components::compose_theme_and_component_css(
            &rinch_theme::css::generate_theme_css(&rinch_theme::Theme::default()),
            mode,
        ));
        doc.append_child(style, css);
        doc.append_child(body, style);
        let bar = doc.create_element("div");
        doc.set_attribute(bar, "class", "rinch-app-menu-bar");
        doc.append_child(body, bar);
        let item = doc.create_element("div");
        doc.set_attribute(item, "class", "rinch-app-menu-item");
        doc.append_child(bar, item);
        let label = doc.create_element("div");
        doc.set_attribute(label, "class", "rinch-app-menu-item__label");
        doc.append_child(item, label);
        let text = doc.create_text("File");
        doc.append_child(label, text);
        doc.resolve_layout(800.0, 600.0);
        let height = doc.tree.get(bar.0).unwrap().layout.height;
        assert_eq!(height, MENU_BAR_HEIGHT as f32, "{mode:?}");
    }
}

#[test]
fn menu_bar_renders_exactly_menu_bar_height() {
    let mut doc = RinchDocument::new();
    let body = doc.body();

    // Theme CSS first: the bar's `border-bottom` colour comes from
    // `var(--rinch-color-border, var(--rinch-color-gray-3))`, and with
    // neither defined the whole declaration is invalid at computed-value
    // time — the border drops to 0 and the bar measures 27px. `run()`
    // always loads the theme, so the test mirrors that.
    let theme_style = doc.create_element("style");
    let theme_css = doc.create_text(&rinch_theme::css::generate_theme_css(
        &rinch_theme::Theme::default(),
    ));
    doc.append_child(theme_style, theme_css);
    doc.append_child(body, theme_style);

    let style = doc.create_element("style");
    let css = doc.create_text(&rinch_components::styles::generate_all_component_styles());
    doc.append_child(style, css);
    doc.append_child(body, style);

    let bar = doc.create_element("div");
    doc.set_attribute(bar, "class", "rinch-app-menu-bar");
    doc.append_child(body, bar);

    let item = doc.create_element("div");
    doc.set_attribute(item, "class", "rinch-app-menu-item");
    doc.append_child(bar, item);

    let label = doc.create_element("div");
    doc.set_attribute(label, "class", "rinch-app-menu-item__label");
    doc.append_child(item, label);
    let text = doc.create_text("File");
    doc.append_child(label, text);

    doc.resolve_layout(800.0, 600.0);

    let height = doc.tree.get(bar.0).unwrap().layout.height;
    assert_eq!(
        height, MENU_BAR_HEIGHT as f32,
        "the rendered menu bar must match the space reserved for it \
         (MENU_BAR_HEIGHT); content sits under the bar otherwise"
    );
}

// ── #527: a click inside an open menu must reach the menu ────────────
//
// These fixtures are the two structures `BorderlessWindow` renders on Linux,
// built from the *real* renderers and the *real* stylesheet — the defect was
// entirely in how those two interact with the window container's own
// `overflow: hidden`, so a hand-written approximation of either would have
// been free to be wrong in exactly the way that hid it.

const VIEWPORT_W: f32 = 1200.0;
const VIEWPORT_H: f32 = 800.0;
/// `BorderlessWindow`'s title bar height, as `app_builder` passes it.
const TITLEBAR_HEIGHT: u32 = 36;

/// Theme CSS then component CSS, as `run()` loads them. The bar's own rules
/// read theme variables, so the order matters.
fn load_stylesheets(doc: &Rc<RefCell<RinchDocument>>, body: rinch_core::dom::NodeId) {
    for css in [
        rinch_theme::css::generate_theme_css(&rinch_theme::Theme::default()),
        rinch_components::styles::generate_all_component_styles(),
    ] {
        let mut d = doc.borrow_mut();
        let style = d.create_element("style");
        let text = d.create_text(&css);
        d.append_child(style, text);
        d.append_child(body, style);
    }
}

/// Every node carrying `class` exactly, in tree order.
fn nodes_with_class(doc: &RinchDocument, class: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let mut stack = vec![doc.tree.body_id];
    while let Some(id) = stack.pop() {
        let Some(node) = doc.tree.get(id) else {
            continue;
        };
        if node
            .attributes()
            .get("class")
            .is_some_and(|c| c.split_whitespace().any(|c| c == class))
        {
            out.push(id);
        }
        stack.extend(node.children.iter().rev().copied());
    }
    out
}

fn rid_of(doc: &RinchDocument, node_id: u64) -> String {
    doc.tree
        .get(node_id)
        .and_then(|n| n.attributes().get("data-rid"))
        .map(str::to_owned)
        .unwrap_or_else(|| panic!("node {node_id} carries no data-rid"))
}

/// The `data-rid` handler a click at `(x, y)` would run: hit-test, then walk
/// up to the nearest ancestor carrying one — what
/// `RinchApp::handle_click_with_button` does.
fn rid_under(doc: &RinchDocument, x: f32, y: f32) -> Option<String> {
    let mut id = crate::app::hit_testing::hit_test(&doc.tree, x, y)?;
    loop {
        let node = doc.tree.get(id)?;
        if let Some(rid) = node.attributes().get("data-rid") {
            return Some(rid.to_owned());
        }
        id = node.parent?;
    }
}

/// Run a node's own `data-rid` handler, as the click dispatcher would.
fn run_rid_handler(doc: &Rc<RefCell<RinchDocument>>, node_id: u64) {
    let rid: usize = rid_of(&doc.borrow(), node_id).parse().unwrap();
    rinch_core::events::dispatch_event(rinch_core::events::EventHandlerId(rid));
}

/// Run a node's `data-onenter` handler, as the hover dispatcher would.
fn run_onenter_handler(doc: &Rc<RefCell<RinchDocument>>, node_id: u64) {
    let id: usize = doc
        .borrow()
        .tree
        .get(node_id)
        .and_then(|n| n.attributes().get("data-onenter"))
        .unwrap_or_else(|| panic!("node {node_id} carries no data-onenter"))
        .parse()
        .unwrap();
    rinch_core::events::dispatch_event(rinch_core::events::EventHandlerId(id));
}

fn center(doc: &RinchDocument, id: u64) -> (f32, f32) {
    let r = rinch_dom::paint::painted_border_box(&doc.tree, id, 1.0);
    (r.center().x as f32, r.center().y as f32)
}

fn is_displayed(doc: &RinchDocument, id: u64) -> bool {
    doc.tree.get(id).unwrap().computed_style.display
        != rinch_dom::computed_style::DisplayValue::None
}

/// `BorderlessWindow`'s InlineTitlebar tree, with menu index 0 open.
///
/// Returns the document plus the ids of the dismiss overlay, the open menu's
/// single entry, and the *other* top-level label — the hover-to-switch
/// target, which the same defect made unreachable.
fn open_inline_menu() -> (Rc<RefCell<RinchDocument>>, u64, u64, u64) {
    let doc = Rc::new(RefCell::new(RinchDocument::new()));
    let body = doc.borrow().body();
    load_stylesheets(&doc, body);

    let doc_as_dom: Rc<RefCell<dyn DomDocument>> = doc.clone();
    let mut scope = RenderScope::new(doc_as_dom, body);
    let active_menu: Signal<i32> = Signal::new(-1);

    let container = scope.create_element("div");
    container.set_attribute("class", "rinch-borderlesswindow");
    container.set_attribute("style", "position: relative;");

    let titlebar = scope.create_element("div");
    titlebar.set_attribute("class", "rinch-borderlesswindow__titlebar");
    container.append_child(&titlebar);

    let content = scope.create_element("div");
    content.set_attribute("class", "rinch-borderlesswindow__content");
    container.append_child(&content);

    let layer = scope.create_element("div");
    layer.set_attribute("class", "rinch-app-menu-bar__inline-layer");
    let overlay = render_inline_overlay(&mut scope, active_menu);
    layer.append_child(&overlay);

    let row = scope.create_element("div");
    row.set_attribute("class", "rinch-app-menu-bar__inline-row");
    let theme_menu = Menu::new().item(
        MenuItem::new("Toggle Dark Mode")
            .shortcut("Ctrl+D")
            .on_click(|| {}),
    );
    let help_menu = Menu::new().item(MenuItem::new("About").on_click(|| {}));
    let menus: Vec<(&str, &Menu)> = vec![("Theme", &theme_menu), ("Help", &help_menu)];
    row.append_child(&render_menu_items_inline(&mut scope, &menus, active_menu));
    layer.append_child(&row);
    container.append_child(&layer);
    doc.borrow_mut().append_child(body, container.node_id());

    // Open the first menu through its own label handler, as a click does.
    let label = nodes_with_class(&doc.borrow(), "rinch-app-menu-item__label")[0];
    run_rid_handler(&doc, label);
    doc.borrow_mut().resolve_layout(VIEWPORT_W, VIEWPORT_H);

    let (entry_id, other_label_id) = {
        let d = doc.borrow();
        let entries = nodes_with_class(&d, "rinch-app-menu-entry");
        let labels = nodes_with_class(&d, "rinch-app-menu-item__label");
        assert_eq!(entries.len(), 2, "one entry per menu");
        assert_eq!(labels.len(), 2, "one label per top-level menu");
        assert!(active_menu.get() == 0, "the first menu is open");
        (entries[0], labels[1])
    };
    (doc, overlay.node_id().0, entry_id, other_label_id)
}

/// The open dropdown sits *inside* the window container, and the dismiss
/// overlay is `position: fixed`, which hoists it to its nearest ancestor
/// stacking context — here `.rinch-app-menu-bar__inline-layer`, the row's
/// own parent (#545). That is the point: it used to be hoisted out to the
/// **body** instead, and the container's `overflow: hidden` used to make
/// *that* a stacking context too, so the overlay's `z-index: 199` and the
/// menu row's `201` were compared across two different contexts — which
/// `z-index` does not do — and the overlay covered the menu, so every entry
/// click merely dismissed it (#527). Stage B stopped `overflow` creating a
/// context and #545 stopped the hoist to the body; both were needed before
/// the overlay could be `fixed` again. See [`super::build_overlay`].
#[test]
fn a_click_inside_an_open_dropdown_runs_the_entry_not_the_dismiss_overlay() {
    let (doc, overlay_id, entry_id, _) = open_inline_menu();
    let d = doc.borrow();

    let (x, y) = center(&d, entry_id);
    let entry_rid = rid_of(&d, entry_id);
    let overlay_rid = rid_of(&d, overlay_id);

    // The fixture must not be degenerate: the entry has to be somewhere the
    // overlay also covers, or the two handlers were never in contention and
    // the assertion below would hold however the ordering came out.
    let o = rinch_dom::paint::painted_border_box(&d.tree, overlay_id, 1.0);
    assert!(
        o.contains(peniko::kurbo::Point::new(x as f64, y as f64)),
        "the overlay must cover the entry's centre for this test to \
         discriminate; overlay = {o:?}, entry centre = ({x}, {y})"
    );

    assert_eq!(
        rid_under(&d, x, y).as_deref(),
        Some(entry_rid.as_str()),
        "a click at the centre of an open menu entry must run that entry's \
         handler, not the dismiss overlay's ({overlay_rid})"
    );
}

/// The other half of the same ordering, and the guard against "fixing" the
/// dropdown by making the overlay unhittable: a click *outside* the open
/// menu must still reach the overlay and dismiss it.
#[test]
fn a_click_outside_an_open_menu_still_reaches_the_dismiss_overlay() {
    let (doc, overlay_id, _, _) = open_inline_menu();
    let d = doc.borrow();
    let overlay_rid = rid_of(&d, overlay_id);

    // The window's edges, not just its middle. The middle is covered by
    // every candidate offset and every candidate size, so it pins nothing
    // about the overlay's geometry — an overlay shifted or shrunk by any
    // amount short of half the window still answers there. This is the
    // layout `BorderlessWindow` apps actually use and the one #527 broke,
    // so it gets the strictest coverage of the three.
    let row = nodes_with_class(&d, "rinch-app-menu-bar__inline-row")[0];
    let row_box = rinch_dom::paint::painted_border_box(&d.tree, row, 1.0);
    let below_row = row_box.y1 as f32 + 2.0;
    assert!(
        row_box.x1 < (VIEWPORT_W - 2.0) as f64,
        "the sample at the top-right corner assumes the menu row does not \
         reach it; row = {row_box:?}"
    );

    for (x, y) in [
        (2.0, below_row),
        (VIEWPORT_W - 2.0, below_row),
        (2.0, VIEWPORT_H - 2.0),
        (VIEWPORT_W - 2.0, VIEWPORT_H - 2.0),
        // Beside the row rather than below it, which pins the top edge.
        (VIEWPORT_W - 2.0, 2.0),
        (VIEWPORT_W / 2.0, VIEWPORT_H / 2.0),
    ] {
        assert_eq!(
            rid_under(&d, x, y).as_deref(),
            Some(overlay_rid.as_str()),
            "a click at ({x}, {y}) must dismiss the open menu"
        );
    }
}

/// Hover-to-switch rides the same hit test (`data-onenter` is resolved from
/// the hovered node), so the overlay swallowed that too: with one menu open,
/// the *other* top-level label was unreachable.
#[test]
fn the_other_top_level_label_is_reachable_while_a_menu_is_open() {
    let (doc, _, _, other_label_id) = open_inline_menu();
    let d = doc.borrow();

    let (x, y) = center(&d, other_label_id);
    let hit = crate::app::hit_testing::hit_test(&d.tree, x, y);
    let mut id = hit.expect("something is under the second menu label");
    loop {
        if id == other_label_id {
            return;
        }
        match d.tree.get(id).and_then(|n| n.parent) {
            Some(p) => id = p,
            None => panic!(
                "the second top-level menu label is not reachable while \
                 another menu is open; hit {hit:?} instead"
            ),
        }
    }
}

/// `BorderlessWindow`'s BelowTitlebar tree — the other Linux layout, whose
/// bar renders under the title bar rather than inside it — menu 0 open.
fn open_below_titlebar_menu() -> (Rc<RefCell<RinchDocument>>, u64, u64) {
    let doc = Rc::new(RefCell::new(RinchDocument::new()));
    let body = doc.borrow().body();
    load_stylesheets(&doc, body);

    let doc_as_dom: Rc<RefCell<dyn DomDocument>> = doc.clone();
    let mut scope = RenderScope::new(doc_as_dom, body);

    let container = scope.create_element("div");
    container.set_attribute("class", "rinch-borderlesswindow");
    container.set_attribute("style", "position: relative;");

    let titlebar = scope.create_element("div");
    titlebar.set_attribute("class", "rinch-borderlesswindow__titlebar");
    container.append_child(&titlebar);

    let theme_menu = Menu::new().item(
        MenuItem::new("Toggle Dark Mode")
            .shortcut("Ctrl+D")
            .on_click(|| {}),
    );
    let menus: Vec<(&str, &Menu)> = vec![("Theme", &theme_menu)];
    let bar = super::render_menu_bar_standalone(&mut scope, &menus, TITLEBAR_HEIGHT);
    container.append_child(&bar);
    doc.borrow_mut().append_child(body, container.node_id());

    let label = nodes_with_class(&doc.borrow(), "rinch-app-menu-item__label")[0];
    run_rid_handler(&doc, label);
    doc.borrow_mut().resolve_layout(VIEWPORT_W, VIEWPORT_H);

    let (overlay_id, entry_id) = {
        let d = doc.borrow();
        (
            nodes_with_class(&d, "rinch-app-menu-bar__overlay")[0],
            nodes_with_class(&d, "rinch-app-menu-entry")[0],
        )
    };
    (doc, overlay_id, entry_id)
}

/// The overlay is an outside-press backdrop: a right or middle press on it
/// closes the open menu too, as it closes a native one (#1093).
#[test]
fn the_overlay_answers_a_press_of_any_button() {
    let (doc, overlay_id, _) = open_below_titlebar_menu();
    let d = doc.borrow();
    assert!(
        d.tree
            .get(overlay_id)
            .unwrap()
            .attributes()
            .contains_key(rinch_core::events::BACKDROP_ATTRIBUTE)
    );
}

/// The below-titlebar layout had the same defect and the same cure, and it
/// is the one whose overlay is not laid out where it has to cover: its
/// *parent* starts `TITLEBAR_HEIGHT` down the window. `position: fixed`
/// makes that irrelevant, which is the whole reason the overlay is fixed —
/// so this test is what catches an offset creeping back in, in either
/// direction. Sampled at **both ends** of the window, where an overlay
/// shifted by `±TITLEBAR_HEIGHT` stops answering; the middle is covered
/// however the box is placed and would prove nothing.
#[test]
fn the_below_titlebar_overlay_covers_the_whole_window() {
    let (doc, overlay_id, entry_id) = open_below_titlebar_menu();
    let d = doc.borrow();
    let overlay_rid = rid_of(&d, overlay_id);

    assert_eq!(
        rid_under(&d, 600.0, 2.0).as_deref(),
        Some(overlay_rid.as_str()),
        "a click on the title bar must dismiss the open menu"
    );
    assert_eq!(
        rid_under(&d, 600.0, VIEWPORT_H - 2.0).as_deref(),
        Some(overlay_rid.as_str()),
        "a click at the bottom of the window must dismiss the open menu"
    );

    let (x, y) = center(&d, entry_id);
    assert_eq!(
        rid_under(&d, x, y).as_deref(),
        Some(rid_of(&d, entry_id).as_str()),
        "…and a click on the entry must still run the entry"
    );
}

/// The third layout: a *non*-borderless window, where `render_with_menu_bar`
/// wraps the app's content itself and there is no `BorderlessWindow`
/// container. Menu 0 open. Returns the overlay's and the entry's ids.
fn open_wrapped_menu() -> (Rc<RefCell<RinchDocument>>, u64, u64) {
    let doc = Rc::new(RefCell::new(RinchDocument::new()));
    let body = doc.borrow().body();
    load_stylesheets(&doc, body);

    let doc_as_dom: Rc<RefCell<dyn DomDocument>> = doc.clone();
    let mut scope = RenderScope::new(doc_as_dom, body);

    let content = scope.create_element("div");
    let filler = scope.create_text("app content");
    content.append_child(&filler);

    let theme_menu = Menu::new().item(
        MenuItem::new("Toggle Dark Mode")
            .shortcut("Ctrl+D")
            .on_click(|| {}),
    );
    let menus: Vec<(&str, &Menu)> = vec![("Theme", &theme_menu)];
    let wrapper = super::render_with_menu_bar(&mut scope, &menus, content, 0);
    doc.borrow_mut().append_child(body, wrapper.node_id());

    let label = nodes_with_class(&doc.borrow(), "rinch-app-menu-item__label")[0];
    run_rid_handler(&doc, label);
    doc.borrow_mut().resolve_layout(VIEWPORT_W, VIEWPORT_H);

    let (overlay_id, entry_id) = {
        let d = doc.borrow();
        (
            nodes_with_class(&d, "rinch-app-menu-bar__overlay")[0],
            nodes_with_class(&d, "rinch-app-menu-entry")[0],
        )
    };
    (doc, overlay_id, entry_id)
}

/// The third layout's containing block is different again — the overlay's
/// parent is the full-viewport wrapper rather than a bar container — so its
/// coverage is pinned separately rather than inferred from the other two.
///
/// This layout was **not** broken by #527: its wrapper carries no
/// `overflow`, so nothing between the bar and the body formed a stacking
/// context and the overlay's `199` was always compared against the bar's
/// `201` in one sequence. The assertions are here to keep a layout that
/// already worked from regressing as the overlay's `position` moved under
/// it — `fixed` to `absolute` for #534, and back for #324's stage C.
#[test]
fn the_wrapped_layout_overlay_covers_the_whole_window() {
    let (doc, overlay_id, entry_id) = open_wrapped_menu();
    let d = doc.borrow();
    let overlay_rid = rid_of(&d, overlay_id);

    // The four corners of the area *below* the bar. The top two pixels of
    // the window are the bar itself in this layout (`top_offset` is 0), and
    // the bar is above the overlay by its `z-index` — a click there
    // correctly reaches no handler at all rather than dismissing.
    let below_bar = MENU_BAR_HEIGHT as f32 + 2.0;
    for (x, y) in [
        (2.0, below_bar),
        (VIEWPORT_W - 2.0, below_bar),
        (2.0, VIEWPORT_H - 2.0),
        (VIEWPORT_W - 2.0, VIEWPORT_H - 2.0),
    ] {
        assert_eq!(
            rid_under(&d, x, y).as_deref(),
            Some(overlay_rid.as_str()),
            "a click at ({x}, {y}) must dismiss the open menu"
        );
    }

    let (x, y) = center(&d, entry_id);
    assert_eq!(
        rid_under(&d, x, y).as_deref(),
        Some(rid_of(&d, entry_id).as_str()),
        "…and a click on the entry must still run the entry"
    );
}

/// A submenu trigger carried no `data-rid` at all, so a click on it reached
/// no handler on any ancestor and opened nothing — while pre-fix the
/// overlay won the hit test outright and closed the whole menu (#527).
///
/// **Two** submenus, and the assertions are about the *second*. With one,
/// `flyout_idx == 0` and `active_flyout.set(flyout_idx)` is indistinguishable
/// from `set(0)` — the fixed point this repo keeps rediscovering. The same
/// fixture pins the pre-existing `data-onenter` hover handler's index for
/// free, which had the identical blind spot, so both are checked here.
#[test]
fn clicking_a_submenu_trigger_opens_its_flyout() {
    let doc = Rc::new(RefCell::new(RinchDocument::new()));
    let body = doc.borrow().body();
    load_stylesheets(&doc, body);

    let doc_as_dom: Rc<RefCell<dyn DomDocument>> = doc.clone();
    let mut scope = RenderScope::new(doc_as_dom, body);
    let active_menu: Signal<i32> = Signal::new(-1);

    let container = scope.create_element("div");
    container.set_attribute("class", "rinch-borderlesswindow");
    container.set_attribute("style", "position: relative;");
    let layer = scope.create_element("div");
    layer.set_attribute("class", "rinch-app-menu-bar__inline-layer");
    layer.append_child(&render_inline_overlay(&mut scope, active_menu));
    let row = scope.create_element("div");
    row.set_attribute("class", "rinch-app-menu-bar__inline-row");

    let goto = Menu::new().item(MenuItem::new("Overview").on_click(|| {}));
    let recent = Menu::new().item(MenuItem::new("Reopen").on_click(|| {}));
    let view = Menu::new().submenu("Go To", goto).submenu("Recent", recent);
    let menus: Vec<(&str, &Menu)> = vec![("View", &view)];
    row.append_child(&render_menu_items_inline(&mut scope, &menus, active_menu));
    layer.append_child(&row);
    container.append_child(&layer);
    doc.borrow_mut().append_child(body, container.node_id());

    active_menu.set(0);
    doc.borrow_mut().resolve_layout(VIEWPORT_W, VIEWPORT_H);

    let (triggers, flyouts) = {
        let d = doc.borrow();
        (
            nodes_with_class(&d, "rinch-app-menu-submenu__trigger"),
            nodes_with_class(&d, "rinch-app-menu-submenu__flyout"),
        )
    };
    assert_eq!(triggers.len(), 2, "two submenu triggers");
    assert_eq!(flyouts.len(), 2, "two flyout panels");

    /// Which flyouts are showing, as a `[bool; 2]`.
    fn shown(doc: &Rc<RefCell<RinchDocument>>, flyouts: &[u64]) -> Vec<bool> {
        let d = doc.borrow();
        flyouts.iter().map(|&f| is_displayed(&d, f)).collect()
    }

    assert_eq!(
        shown(&doc, &flyouts),
        [false, false],
        "both flyouts start hidden"
    );

    // The click routes to the second trigger's own handler…
    let (x, y) = center(&doc.borrow(), triggers[1]);
    assert_eq!(
        rid_under(&doc.borrow(), x, y).as_deref(),
        Some(rid_of(&doc.borrow(), triggers[1]).as_str()),
        "a click on a submenu trigger must run the trigger's own handler"
    );

    // …and running it opens the second flyout, not the first.
    run_rid_handler(&doc, triggers[1]);
    doc.borrow_mut().resolve_layout(VIEWPORT_W, VIEWPORT_H);
    assert_eq!(
        shown(&doc, &flyouts),
        [false, true],
        "clicking the second submenu trigger must open the second flyout"
    );
    assert_eq!(
        active_menu.get(),
        0,
        "…and must not close the menu it lives in"
    );

    // Hover, the older path, indexes its flyout the same way. Driven from
    // the first trigger so it has to move the selection back, then from the
    // second so neither direction can be a no-op.
    run_onenter_handler(&doc, triggers[0]);
    doc.borrow_mut().resolve_layout(VIEWPORT_W, VIEWPORT_H);
    assert_eq!(
        shown(&doc, &flyouts),
        [true, false],
        "hovering the first submenu trigger must open the first flyout"
    );
    run_onenter_handler(&doc, triggers[1]);
    doc.borrow_mut().resolve_layout(VIEWPORT_W, VIEWPORT_H);
    assert_eq!(
        shown(&doc, &flyouts),
        [false, true],
        "hovering the second submenu trigger must open the second flyout"
    );
}
