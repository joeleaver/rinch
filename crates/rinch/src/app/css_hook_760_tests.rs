//! The four CSS hooks `rinch-components` declares for its own stylesheet, each
//! read back through the **real** cascade (issue #760).
//!
//! # What was wrong
//!
//! Four selectors in the shipped sheet matched nothing, because the component
//! that was supposed to set their hook styled itself inline instead:
//!
//! | Hook | Declared in | Set by |
//! |---|---|---|
//! | `.rinch-tooltip--opened` | nothing at all | `class_string`, matched by no rule |
//! | `.rinch-dropdown-menu--opened` | nothing at all | `class_string`, matched by no rule |
//! | `.rinch-tabs__panel[hidden]` | `styles/tabs.rs` | nobody |
//! | `.rinch-tabs__tab[data-active="true"]` / `--active` | `styles/tabs.rs`, 4 rules | nobody |
//!
//! Three of those were invisible — the components worked, by a different
//! mechanism, and only the next person to reach for the documented hook would
//! have found the silence. The fourth was not: the `default` variant's
//! underline is drawn by a `<div>` the component appends with inline styles,
//! while the 150ms `transition` for it sat on a `::after` rule keyed off
//! `data-active`, so **the tab underline did not animate**.
//!
//! # Why these fixtures mount the real sheet
//!
//! A hook is only wired if the *cascade* answers. Asserting that the component
//! writes an attribute proves nothing about whether a rule matches it, which is
//! the whole of what #760 is about — every one of the four hooks was written
//! somewhere and read nowhere. So each fixture goes through
//! [`mount`], which loads `rinch_components::generate_component_css()`, and
//! asserts on **computed** values.
//!
//! # The colours are declared, not inherited from a theme
//!
//! `generate_component_css()` carries no theme variables, so
//! `var(--rinch-tabs-color, var(--rinch-primary-color))` would be invalid at
//! computed-value time and `background-color` would compute to `transparent` in
//! *both* tab states. A transition fixture written that way sits exactly on the
//! fixed point it is meant to measure: nothing changes, nothing animates, and it
//! passes against a build where the hook is still dead. [`THEME`] therefore
//! declares the two variables the tab rules read, so the active and inactive
//! values are concrete and different.

use super::*;

// `rsx!` writes absolute `rinch::` paths, and this *is* the rinch crate.
use crate as rinch;
use rinch_core::element::IntoEventHandler;
use rinch_macros::rsx;

use rinch_components::{
    DropdownMenu, DropdownMenuDropdown, DropdownMenuItem, DropdownMenuTarget, Tab, Tabs, TabsList,
    TabsPanel, Tooltip,
};
use rinch_core::events::{EventHandlerId, dispatch_event};
use rinch_core::{Callback, Component, Signal};
use rinch_dom::computed_style::DisplayValue;
use std::rc::Rc;

const VIEWPORT: (f32, f32) = (800.0, 600.0);

/// The two custom properties `styles/tabs.rs` reads for its active colour, plus
/// the dimmed colour the inactive tab inherits, given concrete values so a
/// change between the two states is a real change. See the module doc.
const THEME: &str = ":root { --rinch-tabs-color: rgb(20, 90, 200); \
                    --rinch-color-dimmed: rgb(130, 130, 130); \
                    --rinch-color-border: rgb(200, 200, 200); \
                    --rinch-color-body: rgb(250, 250, 250); }";

const ACTIVE: peniko::Color = peniko::Color::from_rgb8(20, 90, 200);
const WHITE: peniko::Color = peniko::Color::from_rgb8(255, 255, 255);

// ── harness ──────────────────────────────────────────────────────────────

/// Mount `build` under the real component stylesheet plus [`THEME`].
fn mount(build: impl Fn(&mut RenderScope) -> NodeHandle + 'static) -> RinchApp {
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let child = build(scope);
        root.append_child(&child);
        root
    });
    app.mount_component(VIEWPORT.0, VIEWPORT.1);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_components::generate_component_css());
        d.load_css(THEME);
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    // Loading the sheet *after* the first layout is itself a style change, and
    // a property the sheet now declares a `transition` for can start one on that
    // pass. Run those to completion before the fixture looks at anything: while
    // a transition is live the cascade's resolved value is overwritten by the
    // interpolated one, so a colour assertion would read a frame of an animation
    // nothing in the test asked for, and a `running()` count after the switch
    // could not tell a new transition from a left-over one.
    finish_transitions(&mut app);
    app
}

/// Complete every running transition and drop it, so the document is settled.
fn finish_transitions(app: &mut RinchApp) {
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        let far_future = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.0
            + 10_000.0;
        rinch_dom::transition::tick_transitions(&mut d.tree, far_future);
    }
    app.resolve_and_repaint(VIEWPORT.0 + 0.5, VIEWPORT.1);
}

/// Lay out again at a *different* viewport: `resolve_layout` early-returns on a
/// clean tree, so re-resolving at the same size would measure nothing.
fn settle(app: &mut RinchApp, nth: f32) {
    app.resolve_and_repaint(VIEWPORT.0 + nth, VIEWPORT.1);
}

fn nodes_with_class(app: &RinchApp, class: &str) -> Vec<u64> {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let mut found: Vec<u64> = d
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.attributes()
                .get("class")
                .is_some_and(|c| c.split_whitespace().any(|one| one == class))
        })
        .map(|(id, _)| id)
        .collect();
    found.sort_unstable();
    found
}

fn node_with_class(app: &RinchApp, class: &str) -> u64 {
    let found = nodes_with_class(app, class);
    assert_eq!(found.len(), 1, "expected one `{class}`, found {found:?}");
    found[0]
}

fn has_class(app: &RinchApp, node: u64, class: &str) -> bool {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree
        .get(node)
        .and_then(|n| n.attributes().get("class").map(str::to_owned))
        .is_some_and(|c| c.split_whitespace().any(|one| one == class))
}

fn attr(app: &RinchApp, node: u64, name: &str) -> Option<String> {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree
        .get(node)
        .and_then(|n| n.attributes().get(name).map(str::to_owned))
}

fn display_of(app: &RinchApp, node: u64) -> DisplayValue {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree.get(node).unwrap().computed_style.display
}

fn color_of(app: &RinchApp, node: u64) -> Option<peniko::Color> {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree.get(node).unwrap().computed_style.color
}

fn background_of(app: &RinchApp, node: u64) -> Option<peniko::Color> {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree.get(node).unwrap().computed_style.background_color()
}

/// How many transitions are running on `node`.
fn running(app: &RinchApp, node: u64) -> usize {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree
        .animations
        .active_transitions
        .get(&node)
        .map(|m| m.len())
        .unwrap_or(0)
}

/// Whether `node` declares any `transition` at all.
fn declares_a_transition(app: &RinchApp, node: u64) -> bool {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    !d.tree.get(node).unwrap().transition_specs().is_empty()
}

/// Fire the handler behind a node's `attr`, the way the click/hover paths do.
fn fire(app: &RinchApp, node: u64, name: &str) {
    let rid = attr(app, node, name)
        .unwrap_or_else(|| panic!("node {node} carries no `{name}`"))
        .parse::<usize>()
        .expect("a handler id");
    assert!(
        dispatch_event(EventHandlerId(rid)),
        "the `{name}` handler on node {node} did not dispatch"
    );
}

// ── 1. Tooltip ───────────────────────────────────────────────────────────

fn tooltip_app(opened: bool, disabled: bool) -> RinchApp {
    mount(move |scope| {
        let target = scope.create_element("span");
        Tooltip {
            label: "Hi".to_string(),
            opened,
            disabled,
            ..Default::default()
        }
        .render(scope, &[target])
    })
}

/// Hovering toggles `rinch-tooltip--opened` on the root, and **that class** is
/// what shows the content.
///
/// Both halves are needed and neither implies the other: before #760 the
/// content really did reveal (from an inline write) while the class was absent,
/// and a fix that set the class without adding the rule would leave the content
/// hidden.
#[test]
fn hovering_a_tooltip_toggles_the_opened_class_and_the_cascade_reveals_it() {
    let mut app = tooltip_app(false, false);
    let root = node_with_class(&app, "rinch-tooltip");
    let content = node_with_class(&app, "rinch-tooltip__content");

    assert!(
        !has_class(&app, root, "rinch-tooltip--opened"),
        "an un-hovered tooltip does not carry the class"
    );
    assert_eq!(
        display_of(&app, content),
        DisplayValue::None,
        "and its content is hidden by `.rinch-tooltip__content`'s own rule"
    );

    fire(&app, root, "data-onenter");
    settle(&mut app, 1.0);
    assert!(
        has_class(&app, root, "rinch-tooltip--opened"),
        "hover adds the class the component has always advertised"
    );
    assert_eq!(
        display_of(&app, content),
        DisplayValue::Block,
        "and `.rinch-tooltip--opened > .rinch-tooltip__content` reveals it"
    );
    assert_eq!(
        attr(&app, content, "style"),
        None,
        "the reveal is the cascade's, not an inline `style` rewrite"
    );

    fire(&app, root, "data-onleave");
    settle(&mut app, 2.0);
    assert!(
        !has_class(&app, root, "rinch-tooltip--opened"),
        "leaving takes the class off again"
    );
    assert_eq!(display_of(&app, content), DisplayValue::None);
}

/// `opened: true` with no hover: `class_string` carries the class, so the
/// static case reaches the same rule.
///
/// The `style` assertion is what makes this discriminating rather than a fixed
/// point. `class_string` emitted `--opened` before #760 too, and the old inline
/// write also left the content at `display: block` — so the first two
/// assertions held against the broken code as readily as against this one, and
/// only "nobody wrote an inline style" tells the two mechanisms apart.
#[test]
fn a_statically_opened_tooltip_is_shown_by_the_same_rule() {
    let app = tooltip_app(true, false);
    let root = node_with_class(&app, "rinch-tooltip");
    let content = node_with_class(&app, "rinch-tooltip__content");
    assert!(has_class(&app, root, "rinch-tooltip--opened"));
    assert_eq!(display_of(&app, content), DisplayValue::Block);
    assert_eq!(
        attr(&app, content, "style"),
        None,
        "and it is the rule that shows it, not an inline `display: block`"
    );
}

/// `disabled` beats `opened`, which is a **source-order** fact rather than a
/// specificity one: `.rinch-tooltip--disabled > .rinch-tooltip__content` and
/// `.rinch-tooltip--opened > .rinch-tooltip__content` are both (0,2,0), so the
/// disabled rule only wins because it is later in `styles/tooltip.rs`.
///
/// Moving it above the `--opened` rule is the mutant this kills.
#[test]
fn a_disabled_tooltip_stays_hidden_even_when_opened() {
    let app = tooltip_app(true, true);
    let root = node_with_class(&app, "rinch-tooltip");
    assert!(
        has_class(&app, root, "rinch-tooltip--opened")
            && has_class(&app, root, "rinch-tooltip--disabled"),
        "the fixture really does put both classes on the root, or it proves nothing"
    );
    assert_eq!(
        display_of(&app, node_with_class(&app, "rinch-tooltip__content")),
        DisplayValue::None,
        "`--disabled` is declared after `--opened`, and ties go to the later rule"
    );
}

// ── 2. DropdownMenu ──────────────────────────────────────────────────────

/// Opening toggles `rinch-dropdown-menu--opened` on the root, and that one
/// class reveals **both** the panel and the outside-click backdrop.
#[test]
fn opening_a_dropdown_menu_toggles_the_opened_class_and_reveals_panel_and_backdrop() {
    let opened = Signal::new(false);
    let mut app = mount(move |scope| {
        let target = DropdownMenuTarget.render(scope, &[]);
        let item_text = scope.create_text("One");
        let item = DropdownMenuItem::default().render(scope, &[item_text]);
        let dropdown = DropdownMenuDropdown.render(scope, &[item]);
        DropdownMenu {
            opened_fn: Some(Rc::new(move || opened.get())),
            on_close: Some(Callback::new(|| {})),
            ..Default::default()
        }
        .render(scope, &[target, dropdown])
    });

    let root = node_with_class(&app, "rinch-dropdown-menu");
    let panel = node_with_class(&app, "rinch-dropdown-menu__dropdown");
    let backdrop = node_with_class(&app, "rinch-dropdown-menu__backdrop");

    assert!(!has_class(&app, root, "rinch-dropdown-menu--opened"));
    assert_eq!(display_of(&app, panel), DisplayValue::None);
    assert_eq!(display_of(&app, backdrop), DisplayValue::None);

    opened.set(true);
    settle(&mut app, 1.0);
    assert!(
        has_class(&app, root, "rinch-dropdown-menu--opened"),
        "the class the component has always advertised is now the open state"
    );
    assert_eq!(
        display_of(&app, panel),
        DisplayValue::Block,
        "the `.rinch-dropdown-menu--opened` panel rule reveals the panel"
    );
    assert_eq!(
        display_of(&app, backdrop),
        DisplayValue::Block,
        "and the same class reveals the backdrop, which used to need an effect of its own"
    );
    // Since #1764 the panel carries its placement inline (insets and a
    // pinned width, `floating.rs`), but never its `display`.
    for (node, what) in [(panel, "panel"), (backdrop, "backdrop")] {
        let style = attr(&app, node, "style").unwrap_or_default();
        assert!(
            !style.contains("display") && !style.contains("visibility"),
            "the {what}'s reveal is the cascade's, not an inline `style` rewrite: {style:?}"
        );
    }
    assert_eq!(
        attr(&app, backdrop, "style"),
        None,
        "the backdrop is not placed"
    );

    opened.set(false);
    settle(&mut app, 2.0);
    assert!(!has_class(&app, root, "rinch-dropdown-menu--opened"));
    assert_eq!(display_of(&app, panel), DisplayValue::None);
    assert_eq!(display_of(&app, backdrop), DisplayValue::None);
}

/// The licence for revealing that panel with `display` at all: nothing on it
/// declares a `transition`, so css-transitions-1 §3 has nothing to refuse.
///
/// This is the #751 rule read as a precondition rather than an audit. The day
/// `styles/dropdown_menu.rs` grows a fade on the panel, this fails and says to
/// take the panel off `display` first — which is what `Popover` does.
#[test]
fn the_dropdown_panel_declares_no_transition_so_a_display_reveal_is_legitimate() {
    let app = mount(move |scope| {
        let target = DropdownMenuTarget.render(scope, &[]);
        let dropdown = DropdownMenuDropdown.render(scope, &[]);
        DropdownMenu {
            opened: true,
            ..Default::default()
        }
        .render(scope, &[target, dropdown])
    });
    let panel = node_with_class(&app, "rinch-dropdown-menu__dropdown");
    assert!(
        !declares_a_transition(&app, panel),
        "`.rinch-dropdown-menu__dropdown` declares a transition now — a `display` \
         reveal refuses it (issue #751). Keep the panel rendered \
         (`visibility`/`opacity`) the way `styles/popover.rs` does, then delete \
         this assertion."
    );
}

// ── helpers the nesting and wrapper sections share ──────────────────────

fn parent_of(app: &RinchApp, node: u64) -> Option<u64> {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    d.tree.get(node).and_then(|n| n.parent)
}

fn is_inside(app: &RinchApp, node: u64, ancestor: u64) -> bool {
    let mut cur = parent_of(app, node);
    while let Some(p) = cur {
        if p == ancestor {
            return true;
        }
        cur = parent_of(app, p);
    }
    false
}

/// The one node carrying `data-probe="{marker}"`.
fn probe(app: &RinchApp, marker: &str) -> u64 {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let found: Vec<u64> = d
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.attributes()
                .get("data-probe")
                .is_some_and(|v| v == marker)
        })
        .map(|(id, _)| id)
        .collect();
    assert_eq!(found.len(), 1, "expected one `[data-probe={marker}]`");
    found[0]
}

/// The one node with `class` whose parent is `parent`.
fn child_with_class(app: &RinchApp, parent: u64, class: &str) -> u64 {
    let found: Vec<u64> = nodes_with_class(app, class)
        .into_iter()
        .filter(|n| parent_of(app, *n) == Some(parent))
        .collect();
    assert_eq!(found.len(), 1, "expected one `{class}` under node {parent}");
    found[0]
}

// The sections after the first two, one file each.
mod nesting;
mod pseudo_gap;
mod tabs;
mod wrappers;
