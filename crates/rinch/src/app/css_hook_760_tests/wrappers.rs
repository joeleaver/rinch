//! Section 6: the panel is not always a direct child.

use super::*;

// ── 6. Wrappers: the panel is not always a direct child ──────────────────
//
// Round 2 answered the nesting leak with a child combinator on the panel too,
// `.rinch-dropdown-menu--opened > .rinch-dropdown-menu__dropdown`, and that
// broke compositions `main` handles, most of them through a wrapper the caller
// never wrote (second review of #774). `rsx!` puts a `display: contents`
// `<div>` between the menu root and the panel for a `{Option<NodeHandle>}`
// that is a branch's only child (as a direct child of the menu it goes in bare
// since #3274), for every branch of an `if` after the first, for a component
// with a reactive prop inside an `if`, and for a helper component whose body is
// an `if`. Behind any of those the menu never opened.
//
// These fixtures are written with **real `rsx!`**, not `Component::render`:
// every other fixture in this file hand-builds its tree, which is exactly why
// none of them could see a wrapper the macro inserts. Each first asserts the
// wrapper is really there — without one it would be the direct-child control,
// on the fixed point where `>` and the descendant rule agree.

/// Whether `node` is attached to the document.
fn connected(app: &RinchApp, node: u64) -> bool {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let mut cur = Some(node);
    while let Some(c) = cur {
        if c == d.tree.root_id {
            return true;
        }
        cur = d.tree.get(c).and_then(|n| n.parent);
    }
    false
}

/// The one **attached** node with `class` — a branch that was swapped out can
/// leave a detached one in the arena.
fn live_node_with_class(app: &RinchApp, class: &str) -> u64 {
    let found: Vec<u64> = nodes_with_class(app, class)
        .into_iter()
        .filter(|n| connected(app, *n))
        .collect();
    assert_eq!(
        found.len(),
        1,
        "expected one attached `{class}`, found {found:?}"
    );
    found[0]
}

/// Whether `node` is rendered: neither it nor any ancestor computes
/// `display: none`. A `display` read on the panel alone is not enough — on
/// `main` the positional inline write landed on the wrapper, not the panel.
fn rendered(app: &RinchApp, node: u64) -> bool {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let mut cur = Some(node);
    while let Some(c) = cur {
        let n = d.tree.get(c).unwrap();
        if n.computed_style.display == DisplayValue::None {
            return false;
        }
        cur = n.parent;
    }
    true
}

/// The menu opens and closes with its panel behind whatever `shape` put between
/// them: hidden, shown, hidden again.
fn assert_the_menu_opens_through(mut app: RinchApp, opened: Signal<bool>, shape: &str) {
    let menu = live_node_with_class(&app, "rinch-dropdown-menu");
    let panel = live_node_with_class(&app, "rinch-dropdown-menu__dropdown");
    assert!(
        is_inside(&app, panel, menu),
        "{shape}: the panel is in the menu"
    );
    assert_ne!(
        parent_of(&app, panel),
        Some(menu),
        "precondition ({shape}): something sits between the menu root and the panel — \
         without a wrapper this fixture is the direct-child control"
    );

    assert!(
        !rendered(&app, panel),
        "{shape}: the closed menu's panel is hidden"
    );
    opened.set(true);
    settle(&mut app, 1.0);
    assert_eq!(
        live_node_with_class(&app, "rinch-dropdown-menu__dropdown"),
        panel,
        "{shape}: opening does not rebuild the panel"
    );
    assert!(
        rendered(&app, panel),
        "{shape}: the open menu's panel is shown — `.rinch-dropdown-menu--opened` has \
         to reach a panel that is not a direct child of the root"
    );
    opened.set(false);
    settle(&mut app, 2.0);
    assert!(
        !rendered(&app, panel),
        "{shape}: and closing hides it again"
    );
}

/// A `DropdownMenuDropdown` passed as `{Option<NodeHandle>}`, the only child
/// of an `if` branch.
///
/// A branch is one node, so `IntoNode for Option<NodeHandle>` puts a
/// `display: contents` wrapper around it there. Killed by the panel rule
/// respelled `--opened > __dropdown`.
#[test]
fn a_dropdown_passed_as_an_option_opens() {
    let opened = Signal::new(false);
    let app = mount(move |__scope: &mut RenderScope| {
        let shown = Signal::new(true);
        let dropdown: Option<NodeHandle> =
            Some(rsx! { DropdownMenuDropdown { DropdownMenuItem { "One" } } });
        rsx! {
            DropdownMenu { opened_fn: move || opened.get(), on_close: || {},
                DropdownMenuTarget { button { "t" } }
                if shown.get() { {dropdown.clone()} }
            }
        }
    });
    assert_the_menu_opens_through(app, opened, "{Option<NodeHandle>}");
}

/// A `DropdownMenuDropdown` in the `else if` branch of an `if` — so the second
/// of `if loading { … } else if empty { … }` and every branch after it.
///
/// Killed by the panel rule respelled `--opened > __dropdown`.
#[test]
fn a_dropdown_in_an_else_if_branch_opens() {
    let opened = Signal::new(false);
    let mode = Signal::new(2u32);
    let app = mount(move |__scope: &mut RenderScope| {
        rsx! {
            DropdownMenu { opened_fn: move || opened.get(), on_close: || {},
                DropdownMenuTarget { button { "t" } }
                if mode.get() == 1 {
                    span { "loading" }
                } else if mode.get() == 2 {
                    DropdownMenuDropdown { DropdownMenuItem { "One" } }
                }
            }
        }
    });
    assert_the_menu_opens_through(app, opened, "else-if branch");
}

/// A helper component that builds the dropdown, used with a **reactive** prop.
#[derive(Debug, Default)]
struct MenuItems {
    label: String,
}

impl Component for MenuItems {
    fn render(&self, __scope: &mut RenderScope, _children: &[NodeHandle]) -> NodeHandle {
        let label = self.label.clone();
        rsx! { DropdownMenuDropdown { DropdownMenuItem { {label} } } }
    }
}

/// A component with a reactive prop as the body of an `if` branch.
///
/// Killed by the panel rule respelled `--opened > __dropdown`.
#[test]
fn a_reactive_prop_component_in_an_if_opens() {
    let opened = Signal::new(false);
    let label = Signal::new("One".to_string());
    let app = mount(move |__scope: &mut RenderScope| {
        rsx! {
            DropdownMenu { opened_fn: move || opened.get(), on_close: || {},
                DropdownMenuTarget { button { "t" } }
                if true { MenuItems { label: {move || label.get()} } }
            }
        }
    });
    assert_the_menu_opens_through(app, opened, "reactive-prop component in an `if`");
}

/// A helper component whose whole rsx body is an `if`.
#[derive(Debug, Default)]
struct MaybeMenuItems {
    show: bool,
}

impl Component for MaybeMenuItems {
    fn render(&self, __scope: &mut RenderScope, _children: &[NodeHandle]) -> NodeHandle {
        let show = self.show;
        rsx! { if show { DropdownMenuDropdown { DropdownMenuItem { "One" } } } }
    }
}

/// A helper component whose body is control flow.
///
/// Killed by the panel rule respelled `--opened > __dropdown`.
#[test]
fn a_helper_whose_body_is_an_if_opens() {
    let opened = Signal::new(false);
    let app = mount(move |__scope: &mut RenderScope| {
        rsx! {
            DropdownMenu { opened_fn: move || opened.get(), on_close: || {},
                DropdownMenuTarget { button { "t" } }
                MaybeMenuItems { show: true }
            }
        }
    });
    assert_the_menu_opens_through(app, opened, "helper whose body is an `if`");
}

/// A plain author `<div>` around the panel opens too.
///
/// Round 2 documented the opposite ("a panel wrapped in an element of your own
/// stays hidden"), which was true of the `>` rule and is not of this one. Kept
/// as a fixture so that sentence cannot come back without a red test.
#[test]
fn a_dropdown_wrapped_in_an_author_div_opens() {
    let opened = Signal::new(false);
    let app = mount(move |__scope: &mut RenderScope| {
        rsx! {
            DropdownMenu { opened_fn: move || opened.get(), on_close: || {},
                DropdownMenuTarget { button { "t" } }
                div { DropdownMenuDropdown { DropdownMenuItem { "One" } } }
            }
        }
    });
    assert_the_menu_opens_through(app, opened, "author `div`");
}

/// The same wrapper shapes cannot reach `Tooltip`'s content: `Tooltip::render`
/// appends it to the root itself, so the `>` rule is safe there however the
/// tooltip is composed. Here the tooltip is behind an `else if` wrapper and
/// still opens on hover.
#[test]
fn a_tooltip_behind_an_rsx_wrapper_still_opens() {
    let mode = Signal::new(2u32);
    let mut app = mount(move |__scope: &mut RenderScope| {
        rsx! {
            div {
                if mode.get() == 1 {
                    span { "none" }
                } else if mode.get() == 2 {
                    Tooltip { label: "hi", button { "b" } }
                }
            }
        }
    });
    let root = live_node_with_class(&app, "rinch-tooltip");
    let content = live_node_with_class(&app, "rinch-tooltip__content");
    let wrapper = parent_of(&app, root).unwrap();
    assert_eq!(
        attr(&app, wrapper, "class"),
        None,
        "precondition: the tooltip sits in rsx's classless `else if` wrapper"
    );
    assert!(
        attr(&app, wrapper, "style").is_some_and(|s| s.contains("contents")),
        "precondition: and that wrapper is `display: contents`"
    );
    assert_eq!(
        parent_of(&app, content),
        Some(root),
        "the content is the root's own child"
    );
    assert!(!rendered(&app, content));
    fire(&app, root, "data-onenter");
    settle(&mut app, 1.0);
    assert!(
        rendered(&app, content),
        "hovering reveals the content through the wrapper"
    );
}

/// An open `DropdownMenu` inside a **closed** one's target shows its panel.
///
/// Kills the exclusion without its leading `.rinch-dropdown-menu--opened`
/// (`:not(.rinch-dropdown-menu:not(.rinch-dropdown-menu--opened) .rinch-dropdown-menu__dropdown)`),
/// which hides a panel behind **any** closed menu root, open ancestor or not —
/// so a menu in a closed menu's trigger never opens. Every other fixture here
/// survives that mutant (third review of #774).
#[test]
fn an_open_dropdown_menu_in_a_closed_ones_target_is_shown() {
    let outer_open = Signal::new(false);
    let inner_open = Signal::new(false);
    let mut app = mount(move |__scope: &mut RenderScope| {
        rsx! {
            DropdownMenu { opened_fn: move || outer_open.get(), on_close: || {},
                DropdownMenuTarget {
                    DropdownMenu { opened_fn: move || inner_open.get(), on_close: || {},
                        DropdownMenuTarget { button { "inner" } }
                        DropdownMenuDropdown { class: "probe-inner", DropdownMenuItem { "i" } }
                    }
                }
                DropdownMenuDropdown { class: "probe-outer", DropdownMenuItem { "o" } }
            }
        }
    });
    let inner = live_node_with_class(&app, "probe-inner");
    let outer = live_node_with_class(&app, "probe-outer");
    assert!(
        !rendered(&app, inner),
        "the closed inner menu's panel is hidden"
    );
    inner_open.set(true);
    settle(&mut app, 1.0);
    assert!(!rendered(&app, outer), "control: the outer menu is closed");
    assert!(
        rendered(&app, inner),
        "a menu in a closed menu's trigger opens"
    );
}

/// A **closed** menu whose own panel sits behind an rsx wrapper, nested in an
/// open menu's panel, stays closed — and opens with its own menu.
///
/// Kills the exclusion spelled with `>` before the panel
/// (`:not(.rinch-dropdown-menu--opened .rinch-dropdown-menu:not(.rinch-dropdown-menu--opened) > .rinch-dropdown-menu__dropdown)`).
/// That spelling is the obvious way to make the known limit exact, and it turns
/// the limit pin red; this fixture is what says it also brings back round 1's
/// leak for a wrapped nested panel. Without it only the limit pin caught that
/// mutant (third review of #774).
#[test]
fn a_closed_menu_with_a_wrapped_panel_nested_in_an_open_ones_panel_stays_closed() {
    let outer_open = Signal::new(false);
    let inner_open = Signal::new(false);
    let mut app = mount(move |__scope: &mut RenderScope| {
        // A branch's only child, so it is wrapped (a bare one goes in
        // directly since #3274).
        let shown = Signal::new(true);
        let inner_panel: Option<NodeHandle> =
            Some(rsx! { DropdownMenuDropdown { class: "probe-inner", DropdownMenuItem { "i" } } });
        rsx! {
            DropdownMenu { opened_fn: move || outer_open.get(), on_close: || {},
                DropdownMenuTarget { button { "outer" } }
                DropdownMenuDropdown { class: "probe-outer",
                    DropdownMenu { opened_fn: move || inner_open.get(), on_close: || {},
                        DropdownMenuTarget { button { "inner" } }
                        if shown.get() { {inner_panel.clone()} }
                    }
                }
            }
        }
    });
    outer_open.set(true);
    settle(&mut app, 1.0);
    let inner = live_node_with_class(&app, "probe-inner");
    let outer = live_node_with_class(&app, "probe-outer");
    let wrapper = parent_of(&app, inner).unwrap();
    assert!(
        attr(&app, wrapper, "style").is_some_and(|s| s.contains("contents")),
        "precondition: the inner panel sits behind rsx's `display: contents` wrapper"
    );
    assert!(rendered(&app, outer), "control: the outer menu is open");
    assert!(
        !rendered(&app, inner),
        "the closed inner menu's wrapped panel stays hidden"
    );
    inner_open.set(true);
    settle(&mut app, 2.0);
    assert!(rendered(&app, inner), "and opens with its own menu");
}

/// An **open** menu nested in an open menu's panel shows its panel — a submenu.
///
/// The other half of the exclusion in the panel rule: only a *closed* menu root
/// between an open ancestor and a panel hides it. Killed by an exclusion that
/// forgets the `:not(.rinch-dropdown-menu--opened)` on that intermediate root,
/// which hides every nested panel whatever state its own menu is in — and which
/// every other fixture here survives, because each nests a closed menu or none.
#[test]
fn an_open_dropdown_menu_nested_in_an_open_ones_panel_is_shown() {
    let app = mount(move |scope| {
        let inner_target = DropdownMenuTarget.render(scope, &[]);
        let inner_dropdown = DropdownMenuDropdown.render(scope, &[]);
        let inner = DropdownMenu {
            opened: true,
            ..Default::default()
        }
        .render(scope, &[inner_target, inner_dropdown]);
        inner.set_attribute("data-probe", "inner");
        let outer_target = DropdownMenuTarget.render(scope, &[]);
        let outer_dropdown = DropdownMenuDropdown.render(scope, &[inner]);
        let outer = DropdownMenu {
            opened: true,
            ..Default::default()
        }
        .render(scope, &[outer_target, outer_dropdown]);
        outer.set_attribute("data-probe", "outer");
        outer
    });
    let outer = probe(&app, "outer");
    let inner = probe(&app, "inner");
    let outer_panel = child_with_class(&app, outer, "rinch-dropdown-menu__dropdown");
    let inner_panel = child_with_class(&app, inner, "rinch-dropdown-menu__dropdown");
    assert!(
        rendered(&app, outer_panel),
        "control: the outer menu is open"
    );
    assert!(
        rendered(&app, inner_panel),
        "an open menu inside an open menu's panel shows its own panel"
    );
}

/// **The known limit of the panel rule, recorded.** The rule shows a panel under
/// an open root unless a *closed* menu root sits between some open ancestor and
/// the panel. The limit, in the words of the note on that rule in
/// `styles/dropdown_menu.rs`: an open menu C inside the *target* (trigger) of a
/// closed menu B that is itself inside an open menu A stays hidden — B is closed
/// and sits between A and C's panel, though C's own root is open.
///
/// "Inside A" means **either** half of A: B in A's panel **or** in A's target.
/// Both shapes are pinned, because a spelling that repaired only one of them
/// would otherwise pass (third review of #774 measured both, and a deeper stack
/// of closed menus in triggers, as this same limit). All of them opened on
/// `main`.
///
/// A menu in the trigger of a menu in a menu is not a composition anything in the
/// repo builds. This fixture is here so a change to the limit cannot land without
/// someone reading the note on the rule first.
#[test]
fn known_limit_an_open_menu_in_a_closed_menus_target_inside_an_open_menu_stays_hidden() {
    for b_in_a_target in [false, true] {
        let app = mount(move |scope| {
            let c_target = DropdownMenuTarget.render(scope, &[]);
            let c_dropdown = DropdownMenuDropdown.render(scope, &[]);
            let c = DropdownMenu {
                opened: true,
                ..Default::default()
            }
            .render(scope, &[c_target, c_dropdown]);
            c.set_attribute("data-probe", "c");
            let b_target = DropdownMenuTarget.render(scope, &[c]);
            let b_dropdown = DropdownMenuDropdown.render(scope, &[]);
            let b = DropdownMenu {
                opened: false,
                ..Default::default()
            }
            .render(scope, &[b_target, b_dropdown]);
            b.set_attribute("data-probe", "b");
            let (a_target, a_dropdown) = if b_in_a_target {
                (
                    DropdownMenuTarget.render(scope, &[b]),
                    DropdownMenuDropdown.render(scope, &[]),
                )
            } else {
                (
                    DropdownMenuTarget.render(scope, &[]),
                    DropdownMenuDropdown.render(scope, &[b]),
                )
            };
            let a = DropdownMenu {
                opened: true,
                ..Default::default()
            }
            .render(scope, &[a_target, a_dropdown]);
            a.set_attribute("data-probe", "a");
            a
        });
        let shape = if b_in_a_target {
            "B in A's target"
        } else {
            "B in A's panel"
        };
        let a = probe(&app, "a");
        let b = probe(&app, "b");
        let c = probe(&app, "c");
        let a_panel = child_with_class(&app, a, "rinch-dropdown-menu__dropdown");
        let b_panel = child_with_class(&app, b, "rinch-dropdown-menu__dropdown");
        let c_panel = child_with_class(&app, c, "rinch-dropdown-menu__dropdown");
        let c_target = child_with_class(&app, b, "rinch-dropdown-menu__target");
        assert!(rendered(&app, a_panel), "control ({shape}): A is open");
        assert!(!rendered(&app, b_panel), "control ({shape}): B is closed");
        assert!(
            rendered(&app, c_target),
            "control ({shape}): B's target, which holds C, is on screen"
        );
        assert!(
            has_class(&app, c, "rinch-dropdown-menu--opened"),
            "C is open"
        );
        assert!(
            !rendered(&app, c_panel),
            "the documented limit ({shape}): C's panel is hidden. If this has gone red, \
             the panel rule changed — and the obvious edit that makes this shape exact \
             (`> .rinch-dropdown-menu__dropdown` inside the `:not()`) also brings back \
             the nesting leak for a closed menu whose panel sits behind an rsx wrapper. \
             Re-check `a_closed_menu_with_a_wrapped_panel_nested_in_an_open_ones_panel_stays_closed` \
             before touching this pin; only if that is still green, flip this and update \
             the limit in `styles/dropdown_menu.rs` and `component-props.md`"
        );
    }
}
