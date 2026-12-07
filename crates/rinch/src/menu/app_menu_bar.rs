//! The in-app DOM menu bar.
//!
//! Two platforms have no native menu bar to attach a [`Menu`] to. On Linux muda
//! needs a GTK window and winit gives it raw X11/Wayland; in a browser there is
//! no window menu at all. Both get this instead: the same `Menu`/`MenuItem` an
//! app already declares, rendered out of DOM nodes. Hover-to-switch uses
//! `data-onenter` handlers, dispatched by the desktop event loop when the
//! hovered node changes and by `rinch-web`'s pointer delegation in the browser —
//! one renderer, because both backends speak the same `RenderScope`. Dismissal
//! is the same story: a click lands on the overlay's `data-rid`, and Escape
//! arrives through `rinch_core`'s dismiss stack, which both backends already
//! feed.
//!
//! Nothing here touches muda, winit or any windowing stack, so the module builds
//! with `default-features = false`. What it does *not* carry is chord matching:
//! a keystroke arrives with no menu in sight, so the desktop event loop and the
//! browser's keydown listener both go through the registry in
//! [`super::match_shortcut_code`] instead.

// `MenuEntryInner`, not the public `MenuEntryRef`: this module is a descendant
// of `menu`, so it can read the private fields — and it needs
// `MenuItem::callback_owner`, which the public read-only view deliberately does
// not carry, to gate invocation the way `dispatch_menu_event` does.
use super::{Menu, MenuEntryInner};
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::reactive::{Effect, Signal};
use std::rc::Rc;

/// Menu bar height in pixels (labels + padding).
pub const MENU_BAR_HEIGHT: u32 = 28;

/// Wrap `content` with an in-app menu bar rendered from the given menu data.
///
/// `top_offset` is the vertical offset (in px) for the menu bar. For borderless
/// windows with a custom title bar, pass the title bar height (typically 36) so
/// the menu bar appears below it. For regular windows — and for a page in the
/// browser — pass 0.
///
/// Clicking an entry runs its callback straight from the [`Menu`]; it never goes
/// through the callback registry. Keyboard shortcuts do, so a caller that wants
/// the declared chords to work must also call
/// [`register_menu_shortcuts`](super::register_menu_shortcuts) — which is what
/// `rinch_web::mount_with_menu_bar` does, and what `App::menu` does for the
/// desktop by way of `build_native_menu_bar`.
pub fn render_with_menu_bar(
    scope: &mut RenderScope,
    menus: &[(&str, &Menu)],
    content: NodeHandle,
    top_offset: u32,
) -> NodeHandle {
    // -1 = no menu open, 0..N = index of the open menu
    let active_menu: Signal<i32> = Signal::new(-1);

    // Outer wrapper filling the viewport.
    let wrapper = scope.create_element("div");
    wrapper.set_attribute("class", "rinch-app-menu-bar-wrapper");
    // Publish how much window chrome sits above the content. Flow content
    // clears it via the padding-top below, but a `position: fixed` overlay
    // resolves against the real viewport (as it does in a browser, and as it
    // does on rinch-web), so it has no way to know. Custom properties inherit,
    // so any fixed descendant can opt in with
    // `top: var(--rinch-window-top-inset, 0px)`.
    wrapper.set_attribute(
        "style",
        &format!(
            "--rinch-window-top-inset: {}px;",
            top_offset + MENU_BAR_HEIGHT
        ),
    );
    // Also publish it on `body`: overlays are commonly rendered as a root-level
    // sibling of this wrapper rather than inside it, and custom properties
    // inherit down the DOM, not across it.
    scope.body_handle().set_style(
        "--rinch-window-top-inset",
        &format!("{}px", top_offset + MENU_BAR_HEIGHT),
    );

    // Paint order here is z-index, not DOM order: content sits at the bottom,
    // the dismiss overlay above it at `z-index: 199`, and the bar with its
    // dropdowns on top at `201`. That only works because all three are boxes of
    // the *same* stacking context — see [`build_overlay`].

    // Content fills remaining space.
    // padding-top clears space for both the title bar and menu bar.
    let content_wrapper = scope.create_element("div");
    content_wrapper.set_attribute(
        "style",
        &format!(
            "height: 100%; padding-top: {}px; overflow: auto;",
            top_offset + MENU_BAR_HEIGHT
        ),
    );
    content_wrapper.append_child(&content);
    wrapper.append_child(&content_wrapper);

    // Click-outside overlay. Fixed, so it covers the window from wherever this
    // wrapper happens to sit — see [`build_overlay`].
    let overlay = build_overlay(scope, active_menu);
    wrapper.append_child(&overlay);

    // Menu bar row, above the overlay by its `z-index` (DOM order only breaks
    // ties at one z level) and positioned by `absolute`.
    let bar = scope.create_element("div");
    bar.set_attribute(
        "style",
        &format!(
            "position: absolute; top: {}px; left: 0; width: 100%; z-index: 201;",
            top_offset
        ),
    );
    // Reactive class: add --engaged when any menu is open
    {
        let bar_handle = bar.clone();
        Effect::new(move || {
            let cls = if active_menu.get() >= 0 {
                "rinch-app-menu-bar rinch-app-menu-bar--engaged"
            } else {
                "rinch-app-menu-bar"
            };
            bar_handle.set_attribute("class", cls);
        });
    }

    // Build each top-level menu item
    for (idx, &(label, menu)) in menus.iter().enumerate() {
        let item_node = build_top_level_item(scope, label, menu, idx as i32, active_menu);
        bar.append_child(&item_node);
    }

    wrapper.append_child(&bar);

    wrapper
}

/// Render the menu bar + click-outside overlay as a standalone DOM piece.
///
/// Unlike `render_with_menu_bar()`, this does NOT wrap content. It returns an
/// absolutely positioned container carrying its own `z-index`, so it paints
/// above its siblings whatever its position among them; append it last anyway,
/// to keep the markup reading in paint order. The parent must have
/// `position: relative` and the content area needs `padding-top` equal to
/// `MENU_BAR_HEIGHT` to leave space for the bar.
///
/// `top_offset` is the vertical position for the bar (e.g., 36 for titlebar height).
///
/// Shortcuts are the caller's job here too — see [`render_with_menu_bar`].
pub fn render_menu_bar_standalone(
    scope: &mut RenderScope,
    menus: &[(&str, &Menu)],
    top_offset: u32,
) -> NodeHandle {
    let active_menu: Signal<i32> = Signal::new(-1);

    // Container uses absolute positioning so it doesn't participate in flex
    // layout. Within it the overlay (`z-index: 199`) sits below the bar
    // (`201`); both are boxes of this container's own stacking context, which
    // is what makes those two numbers comparable — see [`build_overlay`].
    let container = scope.create_element("div");
    container.set_attribute(
        "style",
        &format!(
            "position: absolute; top: {}px; left: 0; width: 100%; z-index: 200;",
            top_offset
        ),
    );

    // Click-outside overlay. This container sits `top_offset` down the window,
    // but the overlay is `position: fixed` and so is measured from the viewport
    // rather than from it — no compensating offset, and it must not gain one
    // back. See [`build_overlay`].
    let overlay = build_overlay(scope, active_menu);
    container.append_child(&overlay);

    // Menu bar, above the overlay by its `z-index`.
    let bar = scope.create_element("div");
    bar.set_attribute("style", "position: relative; z-index: 201;");
    {
        let bar_handle = bar.clone();
        Effect::new(move || {
            let cls = if active_menu.get() >= 0 {
                "rinch-app-menu-bar rinch-app-menu-bar--engaged"
            } else {
                "rinch-app-menu-bar"
            };
            bar_handle.set_attribute("class", cls);
        });
    }

    for (idx, &(label, menu)) in menus.iter().enumerate() {
        let item_node = build_top_level_item(scope, label, menu, idx as i32, active_menu);
        bar.append_child(&item_node);
    }

    container.append_child(&bar);
    container
}

/// Render just the menu items as a flat row (for inline titlebar layout).
///
/// Returns a flex container with the top-level menu items. Uses a shared
/// `active_menu` signal so the overlay and items stay in sync.
///
/// Only the borderless desktop window lays a menu bar out this way (Linux and Windows, and every
/// platform in a build without `native-menus`), so unlike the two renderers above this one stays
/// crate-internal.
#[cfg(all(
    feature = "windowing",
    any(
        target_os = "linux",
        target_os = "windows",
        not(feature = "native-menus")
    )
))]
pub(crate) fn render_menu_items_inline(
    scope: &mut RenderScope,
    menus: &[(&str, &Menu)],
    active_menu: Signal<i32>,
) -> NodeHandle {
    let row = scope.create_element("div");
    // Reactive class: add --engaged when any menu is open
    {
        let row_handle = row.clone();
        Effect::new(move || {
            let cls = if active_menu.get() >= 0 {
                "rinch-app-menu-bar__inline-items rinch-app-menu-bar--engaged"
            } else {
                "rinch-app-menu-bar__inline-items"
            };
            row_handle.set_attribute("class", cls);
        });
    }

    for (idx, &(label, menu)) in menus.iter().enumerate() {
        let item_node = build_top_level_item(scope, label, menu, idx as i32, active_menu);
        row.append_child(&item_node);
    }

    row
}

/// Render just the click-outside overlay (for inline titlebar layout).
///
/// Uses a shared `active_menu` signal so clicking the overlay closes menus.
#[cfg(all(
    feature = "windowing",
    any(
        target_os = "linux",
        target_os = "windows",
        not(feature = "native-menus")
    )
))]
pub(crate) fn render_inline_overlay(
    scope: &mut RenderScope,
    active_menu: Signal<i32>,
) -> NodeHandle {
    build_overlay(scope, active_menu)
}

/// The click-outside overlay each menu-bar layout puts *under* its menus.
///
/// # Why this takes no offset
///
/// The overlay is `position: fixed` (`.rinch-app-menu-bar__overlay`), so its
/// box is the viewport whichever of the three layouts built it. That is the
/// point: the three put it in three different containing blocks — the wrapper
/// at the window's top-left, the inline menu layer at the same place, and
/// `render_menu_bar_standalone`'s container `top_offset` px down the window —
/// and only the last would need an offset to reach the window's top edge.
/// Giving it one **breaks** it now rather than fixing it: an offset applied to
/// a viewport-anchored box lands it off the top of the window, which is what
/// `the_below_titlebar_overlay_covers_the_whole_window` fails on.
///
/// # Why the `199` and the `201` are comparable
///
/// `z-index` orders boxes within one stacking context and says nothing across
/// two. This overlay is authored to sit *below* the menu row (`199` against the
/// row's `201`), so those two have to land in one sequence.
///
/// They did not, between PR #534 and #324's stage C. `BorderlessWindow`'s
/// container carries `overflow: hidden`, and rinch used to make a stacking
/// context of every clipping box — so the menus stayed trapped inside it at the
/// container's own `z == 0` while a fixed overlay escaped to the viewport at
/// `199` and covered them. Every entry click hit the overlay and merely
/// dismissed the menu (#527), hover with it. #534 worked around that by
/// respelling the overlay `absolute`, which is where the offset came from.
///
/// **Two fixes were needed, not one.** #324 stage B removed the first cause:
/// [`rinch_dom::node::Node::creates_stacking_context`] no longer answers to
/// `overflow`, and a hoisted box carries its own clip chain instead. That alone
/// still would not have made these two numbers comparable in the inline layout,
/// where the overlay's parent `.rinch-app-menu-bar__inline-layer` is
/// `position: absolute; z-index: 200` — a stacking context in its own right. A
/// fixed box used to be hoisted past it to the **body**, leaving `199` in the
/// body's sequence and `201` inside the layer. #545 stops a fixed box at its
/// nearest ancestor stacking context, so the overlay lands in the layer beside
/// the row and the `199` and the `201` meet in one sequence for real.
///
/// The distinction is not academic, but it *was* invisible: hoisted to the body
/// the overlay's `199` would have been compared against the layer's `200`,
/// which orders the same way. Every test below passed either way.
fn build_overlay(scope: &mut RenderScope, active_menu: Signal<i32>) -> NodeHandle {
    let overlay = scope.create_element("div");
    overlay.set_attribute("class", "rinch-app-menu-bar__overlay");
    // Escape closes the open menu, the way it closes every other overlay in
    // rinch (issue #474). The dismiss stack rather than a keyboard interceptor,
    // for the reason the prelude gives: an interceptor is one slot per document,
    // so a menu bar taking it would silently disable a `Modal`'s Escape — and a
    // menu can perfectly well be open over one.
    //
    // The handler answers `false` while no menu is open, so Escape falls through
    // to whatever is underneath rather than being swallowed by a bar that is
    // merely *present*. It is dispatched by
    // `rinch_core::events::dispatch_keyboard_event`, which the desktop shell and
    // rinch-web both already call, so this works on both backends unchanged.
    {
        let handle = rinch_core::events::push_dismiss_handler(overlay.doc_key(), move || {
            if active_menu.get() < 0 {
                return false;
            }
            active_menu.set(-1);
            true
        });
        // Released when the bar unmounts; held until then, or the registration
        // above is a no-op (see `DismissHandle`).
        scope.on_cleanup(move || drop(handle));
    }
    {
        let overlay_handle = overlay.clone();
        Effect::new(move || {
            let style = if active_menu.get() >= 0 {
                ""
            } else {
                "display: none;"
            };
            overlay_handle.set_attribute("style", style);
        });
    }
    // Click overlay → close all menus
    let handler_id = scope.register_handler(move || {
        active_menu.set(-1);
    });
    overlay.set_attribute("data-rid", &handler_id.0.to_string());
    // A press of any button outside dismisses, not only a left one (#1093).
    overlay.set_attribute(rinch_core::events::BACKDROP_ATTRIBUTE, "");
    overlay
}

/// Approximate height of a menu entry for flyout positioning.
const ENTRY_HEIGHT: f32 = 30.0;
/// Approximate height of a separator.
const SEPARATOR_HEIGHT: f32 = 9.0;
/// Approximate height of the menu label row (the dropdown starts below this).
const LABEL_HEIGHT: f32 = 30.0;

/// Build a single top-level menu item (label + dropdown + flyouts).
///
/// Flyouts are rendered as siblings of the dropdown (children of the menu-item)
/// so they are NOT clipped by the dropdown's overflow-y. Flyout visibility is
/// controlled by an `active_flyout` signal set via `data-onenter` on triggers.
fn build_top_level_item(
    scope: &mut RenderScope,
    label: &str,
    menu: &Menu,
    index: i32,
    active_menu: Signal<i32>,
) -> NodeHandle {
    let item = scope.create_element("div");

    // Reactive class: add --opened when this menu is active
    {
        let item_handle = item.clone();
        Effect::new(move || {
            let cls = if active_menu.get() == index {
                "rinch-app-menu-item rinch-app-menu-item--opened"
            } else {
                "rinch-app-menu-item"
            };
            item_handle.set_attribute("class", cls);
        });
    }

    // Hover-to-switch: when engaged (any menu open), entering this item switches to it
    let onenter_id = scope.register_handler(move || {
        if active_menu.get() >= 0 {
            active_menu.set(index);
        }
    });
    item.set_attribute("data-onenter", &onenter_id.0.to_string());

    // Label (clickable)
    let label_node = scope.create_element("div");
    label_node.set_attribute("class", "rinch-app-menu-item__label");
    let text = scope.create_text(label);
    label_node.append_child(&text);

    // Click handler: toggle this menu
    let handler_id = scope.register_handler(move || {
        let current = active_menu.get();
        if current == index {
            active_menu.set(-1);
        } else {
            active_menu.set(index);
        }
    });
    label_node.set_attribute("data-rid", &handler_id.0.to_string());

    item.append_child(&label_node);

    // -1 = no flyout, 0..N = index of the visible flyout
    let active_flyout: Signal<i32> = Signal::new(-1);
    // Close flyouts when this menu closes
    {
        Effect::new(move || {
            if active_menu.get() != index {
                active_flyout.set(-1);
            }
        });
    }

    // Dropdown panel — visibility controlled by the active_menu signal.
    let dropdown = scope.create_element("div");
    // The dropdown scrolls (`max-height: 95vh; overflow-y: auto`) and is window
    // chrome: it is in no overlay's root, and it paints over an open `Modal`.
    // A `lock_scroll` overlay must not take its wheel (#701).
    dropdown.set_attribute(rinch_core::events::SCROLL_LOCK_EXEMPT_ATTRIBUTE, "");
    {
        let dropdown_handle = dropdown.clone();
        Effect::new(move || {
            if active_menu.get() == index {
                dropdown_handle.set_attribute(
                    "class",
                    "rinch-app-menu-item__dropdown rinch-app-menu-item__dropdown--visible",
                );
            } else {
                dropdown_handle.set_attribute("class", "rinch-app-menu-item__dropdown");
            }
        });
    }

    // Build entries into the dropdown and collect flyout data.
    let mut flyouts: Vec<FlyoutData> = Vec::new();
    build_menu_entries_with_flyouts(
        scope,
        &dropdown,
        menu,
        active_menu,
        active_flyout,
        &mut flyouts,
    );

    item.append_child(&dropdown);

    // Render flyouts as siblings of the dropdown (children of menu-item).
    // They escape the dropdown's overflow clip because they're outside it.
    // Position: right of dropdown, vertically aligned with the trigger row.
    // The dropdown starts at top: 100% of menu-item (≈ LABEL_HEIGHT).
    for (flyout_idx, flyout_data) in flyouts.into_iter().enumerate() {
        let flyout_idx = flyout_idx as i32;
        let flyout = scope.create_element("div");
        flyout.set_attribute("class", "rinch-app-menu-submenu__flyout");
        // A scroll container of its own and a sibling of the dropdown, so the
        // dropdown's exemption does not reach it (#701).
        flyout.set_attribute(rinch_core::events::SCROLL_LOCK_EXEMPT_ATTRIBUTE, "");

        let top_px = LABEL_HEIGHT + flyout_data.trigger_y;
        let pos_style = format!("left: 220px; top: {top_px}px;");

        // Reactive visibility: show when this flyout is active AND menu is open
        {
            let flyout_handle = flyout.clone();
            let pos = pos_style.clone();
            Effect::new(move || {
                if active_flyout.get() == flyout_idx && active_menu.get() == index {
                    flyout_handle.set_attribute("style", &format!("{pos} display: block;"));
                } else {
                    flyout_handle.set_attribute("style", &format!("{pos} display: none;"));
                }
            });
        }

        // Build the flyout's menu entries
        build_menu_entries_with_flyouts(
            scope,
            &flyout,
            &flyout_data.menu_snapshot,
            active_menu,
            active_flyout,
            &mut Vec::new(),
        );

        item.append_child(&flyout);
    }

    item
}

/// Data collected for each submenu that needs a flyout.
struct FlyoutData {
    /// Vertical offset of the trigger within the dropdown (px).
    trigger_y: f32,
    /// Snapshot of the submenu's Menu for rendering.
    menu_snapshot: Menu,
}

/// Build menu entries into a container, collecting flyout data for submenus.
///
/// Submenu triggers go into the container. Flyout panels are NOT created here —
/// the caller renders them as siblings of the container so they escape overflow.
fn build_menu_entries_with_flyouts(
    scope: &mut RenderScope,
    container: &NodeHandle,
    menu: &Menu,
    active_menu: Signal<i32>,
    active_flyout: Signal<i32>,
    flyouts: &mut Vec<FlyoutData>,
) {
    let mut y_offset: f32 = 4.0; // dropdown padding-top

    for entry in &menu.entries {
        match entry {
            MenuEntryInner::Item(item) => {
                let enabled = item.enabled;
                let entry_node = scope.create_element("div");
                let mut cls = "rinch-app-menu-entry".to_string();
                if !enabled {
                    cls.push_str(" rinch-app-menu-entry--disabled");
                }
                entry_node.set_attribute("class", &cls);

                // A checkbox or radio item draws its mark in a slot before the
                // label, kept in step with the item's signal by an effect owned
                // by this render (issue #1520).
                if let Some(toggle) = item.toggle.as_ref() {
                    let radio = matches!(toggle.kind, super::ToggleKind::Radio { .. });
                    entry_node.set_attribute(
                        "role",
                        if radio {
                            "menuitemradio"
                        } else {
                            "menuitemcheckbox"
                        },
                    );
                    let mark = scope.create_element("span");
                    let glyph = scope.create_text(if radio { "\u{2022}" } else { "\u{2713}" });
                    mark.append_child(&glyph);
                    entry_node.append_child(&mark);
                    let is_on = Rc::clone(&toggle.is_on);
                    let (mark, row) = (mark.clone(), entry_node.clone());
                    Effect::new(move || {
                        let on = is_on().unwrap_or(false);
                        mark.set_attribute(
                            "class",
                            if on {
                                "rinch-app-menu-entry__check rinch-app-menu-entry__check--on"
                            } else {
                                "rinch-app-menu-entry__check"
                            },
                        );
                        row.set_attribute("aria-checked", if on { "true" } else { "false" });
                    });
                }

                let label_span = scope.create_element("span");
                label_span.set_attribute("class", "rinch-app-menu-entry__label");
                let text = scope.create_text(&item.label);
                label_span.append_child(&text);
                entry_node.append_child(&label_span);

                if let Some(shortcut) = item.shortcut.as_deref() {
                    let shortcut_span = scope.create_element("span");
                    shortcut_span.set_attribute("class", "rinch-app-menu-entry__shortcut");
                    let shortcut_text = scope.create_text(shortcut);
                    shortcut_span.append_child(&shortcut_text);
                    entry_node.append_child(&shortcut_span);
                }

                if enabled {
                    if let Some(cb) = item.activation() {
                        // The item is invoked straight from the `Menu` here — it
                        // never goes through the callback registry — so this
                        // path has to apply the #183 lifetime rule itself, or a
                        // click would run a callback whose component has
                        // unmounted and read its freed signals.
                        let owner = item.callback_owner.clone();
                        let frame = item.callback_frame;
                        let handler_id = scope.register_handler(move || {
                            active_menu.set(-1);
                            super::invoke_menu_callback(&cb, owner.as_ref(), frame);
                        });
                        entry_node.set_attribute("data-rid", &handler_id.0.to_string());
                    }
                }

                container.append_child(&entry_node);
                y_offset += ENTRY_HEIGHT;
            }
            MenuEntryInner::Separator => {
                let sep = scope.create_element("div");
                sep.set_attribute("class", "rinch-app-menu-separator");
                container.append_child(&sep);
                y_offset += SEPARATOR_HEIGHT;
            }
            MenuEntryInner::Submenu { label, menu } => {
                // Record flyout data — the flyout itself is rendered by the caller
                let flyout_idx = flyouts.len() as i32;
                flyouts.push(FlyoutData {
                    trigger_y: y_offset,
                    menu_snapshot: menu.clone(),
                });

                // Build just the trigger row (no nested dropdown)
                let trigger = scope.create_element("div");
                trigger.set_attribute("class", "rinch-app-menu-submenu__trigger");

                let label_span = scope.create_element("span");
                label_span.set_attribute("class", "rinch-app-menu-submenu__label");
                let text = scope.create_text(label);
                label_span.append_child(&text);
                trigger.append_child(&label_span);

                let arrow = scope.create_element("span");
                arrow.set_attribute("class", "rinch-app-menu-submenu__arrow");
                let arrow_text = scope.create_text("\u{203A}");
                arrow.append_child(&arrow_text);
                trigger.append_child(&arrow);

                // Hover shows the flyout
                let enter_id = scope.register_handler(move || {
                    active_flyout.set(flyout_idx);
                });
                trigger.set_attribute("data-onenter", &enter_id.0.to_string());

                // …and so does a click. Hover normally gets there first, so
                // this is a backstop — but without it a click on the trigger
                // finds no `data-rid` on the trigger or on any ancestor of it,
                // and so runs nothing at all. (Before #527 was fixed it was
                // worse than nothing: the dismiss overlay won the hit test
                // outright and closed the whole menu. That was the overlay
                // being above the trigger in paint order, not the click
                // "falling through" to it — the dispatcher's walk is up the
                // ancestor chain, and it never leaves the menu.)
                //
                // Carrying a `data-rid` also makes the trigger match every
                // other element in the bar for focus: the walk in
                // `click_handling.rs` that chooses `ClickFocus::PreserveEditor`
                // over `Blur` stops at any `data-rid`, so clicking a submenu
                // trigger no longer blurs a focused rich-text editor the way it
                // used to, while labels, entries and the overlay always
                // preserved it.
                let click_id = scope.register_handler(move || {
                    active_flyout.set(flyout_idx);
                });
                trigger.set_attribute("data-rid", &click_id.0.to_string());

                container.append_child(&trigger);
                y_offset += ENTRY_HEIGHT;
            }
        }
    }
}

// The fixtures below mount the real renderers against the real stylesheet
// through `RinchDocument` and hit-test them with the desktop dispatcher's own
// walk, so they need the desktop backend — and the inline layout they cover is
// the borderless Linux window's.
#[cfg(all(
    test,
    feature = "windowing",
    feature = "components",
    feature = "theme",
    target_os = "linux"
))]
mod tests {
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
}

// ── The renderer with no desktop backend under it ───────────────────────────
//
// The suite above mounts the real stylesheet through `RinchDocument` and so
// needs `windowing`. These do not: they drive the renderer against rinch-core's
// headless document double, which is the configuration a `rinch-web` build
// compiles — `--no-default-features --features components,theme`. If the module
// ever re-acquires a dependency on muda, winit or rinch-dom, these stop
// compiling, which is the point of them.
#[cfg(test)]
mod portable_tests {
    use super::*;
    use crate::menu::{Menu, MenuItem};
    use rinch_core::dom::mock::MockDomDocument;
    use rinch_core::dom::{DomDocument, NodeId};
    use rinch_core::events::{KeyEventData, dispatch_keyboard_event};
    use std::cell::{Cell, RefCell};

    struct Harness {
        doc: Rc<RefCell<dyn DomDocument>>,
        scope: RenderScope,
    }

    fn harness() -> Harness {
        let doc: Rc<RefCell<dyn DomDocument>> = Rc::new(RefCell::new(MockDomDocument::new()));
        let body = doc.borrow_mut().create_element("div");
        let scope = RenderScope::new(doc.clone(), body);
        Harness { doc, scope }
    }

    /// Every node carrying `class` exactly, in tree order.
    fn nodes_with_class(h: &Harness, root: NodeId, class: &str) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let doc = h.doc.borrow();
            if doc
                .get_attribute(id, "class")
                .is_some_and(|c| c.split_whitespace().any(|c| c == class))
            {
                out.push(id);
            }
            let mut kids = doc.get_children(id);
            kids.reverse();
            drop(doc);
            stack.extend(kids);
        }
        out
    }

    /// Run a node's own `data-rid` handler, as a click dispatcher would.
    fn click(h: &Harness, id: NodeId) {
        let rid: usize = h
            .doc
            .borrow()
            .get_attribute(id, "data-rid")
            .unwrap_or_else(|| panic!("node {id:?} carries no data-rid"))
            .parse()
            .unwrap();
        rinch_core::events::dispatch_event(rinch_core::events::EventHandlerId(rid));
    }

    fn escape() -> bool {
        dispatch_keyboard_event(&KeyEventData::new("Escape", "Escape"))
    }

    fn demo_menu(fired: Rc<Cell<u32>>) -> Menu {
        Menu::new()
            .item(MenuItem::new("New").shortcut("Ctrl+N").on_click(move || {
                fired.set(fired.get() + 1);
            }))
            .separator()
            .item(MenuItem::new("Save").enabled(false))
    }

    /// The whole click path, with no desktop backend anywhere: open the menu,
    /// run an entry, and watch the menu close behind it.
    #[test]
    fn a_click_opens_a_menu_and_an_entry_runs_its_callback() {
        let mut h = harness();
        let fired = Rc::new(Cell::new(0u32));
        let menu = demo_menu(fired.clone());
        let content = h.scope.create_element("div");
        let root = render_with_menu_bar(&mut h.scope, &[("File", &menu)], content, 0);

        let visible = |h: &Harness| {
            nodes_with_class(h, root.node_id(), "rinch-app-menu-item__dropdown--visible").len()
        };
        assert_eq!(visible(&h), 0, "no menu is open before anything is clicked");

        let label = nodes_with_class(&h, root.node_id(), "rinch-app-menu-item__label")[0];
        click(&h, label);
        assert_eq!(visible(&h), 1, "clicking the label opens its dropdown");

        let entry = nodes_with_class(&h, root.node_id(), "rinch-app-menu-entry")[0];
        click(&h, entry);
        assert_eq!(fired.get(), 1, "the entry ran its callback");
        assert_eq!(visible(&h), 0, "and the menu closed behind it");
    }

    /// A disabled entry carries no handler at all, so it cannot be clicked into
    /// running — the greyed-out rendering is not the only thing stopping it.
    #[test]
    fn a_disabled_entry_carries_no_click_handler() {
        let mut h = harness();
        let menu = demo_menu(Rc::new(Cell::new(0)));
        let content = h.scope.create_element("div");
        let root = render_with_menu_bar(&mut h.scope, &[("File", &menu)], content, 0);

        let disabled = nodes_with_class(&h, root.node_id(), "rinch-app-menu-entry--disabled");
        assert_eq!(disabled.len(), 1);
        assert!(
            h.doc
                .borrow()
                .get_attribute(disabled[0], "data-rid")
                .is_none(),
            "a disabled entry must not be clickable"
        );
    }

    /// Escape closes the open menu, through the dismiss stack both backends
    /// already feed — and, when no menu is open, falls through untouched rather
    /// than being swallowed by a bar that is merely on screen.
    #[test]
    fn escape_closes_an_open_menu_and_otherwise_falls_through() {
        let mut h = harness();
        let menu = demo_menu(Rc::new(Cell::new(0)));
        let content = h.scope.create_element("div");
        let root = render_with_menu_bar(&mut h.scope, &[("File", &menu)], content, 0);

        assert!(
            !escape(),
            "with no menu open, Escape belongs to whatever is underneath"
        );

        let label = nodes_with_class(&h, root.node_id(), "rinch-app-menu-item__label")[0];
        click(&h, label);
        assert_eq!(
            nodes_with_class(&h, root.node_id(), "rinch-app-menu-item__dropdown--visible").len(),
            1
        );

        assert!(escape(), "an open menu consumes the key");
        assert_eq!(
            nodes_with_class(&h, root.node_id(), "rinch-app-menu-item__dropdown--visible").len(),
            0,
            "Escape closed the menu"
        );
        assert!(!escape(), "and the bar goes back to passing Escape through");
    }

    /// Issue #1520: a checkbox row draws a mark that follows its signal — on
    /// an app write as well as on a click — and says so to assistive tech.
    #[test]
    fn a_checkbox_entry_mark_follows_its_signal() {
        let mut h = harness();
        let on = rinch_core::reactive::Signal::new(false);
        let model = rinch_core::reactive::Signal::new(2u8);
        let menu = Menu::new()
            .item(MenuItem::checkbox("Mute", on))
            .item(MenuItem::radio("One", model, 1))
            .item(MenuItem::radio("Two", model, 2));
        let content = h.scope.create_element("div");
        let root = render_with_menu_bar(&mut h.scope, &[("View", &menu)], content, 0);
        let root = root.node_id();

        let on_marks =
            |h: &Harness| nodes_with_class(h, root, "rinch-app-menu-entry__check--on").len();
        let rows = nodes_with_class(&h, root, "rinch-app-menu-entry");
        let attr = |h: &Harness, id, a: &str| h.doc.borrow().get_attribute(id, a);
        assert_eq!(
            nodes_with_class(&h, root, "rinch-app-menu-entry__check").len(),
            3
        );
        assert_eq!(on_marks(&h), 1, "only the selected radio option is marked");
        assert_eq!(
            attr(&h, rows[0], "role").as_deref(),
            Some("menuitemcheckbox")
        );
        assert_eq!(attr(&h, rows[1], "role").as_deref(), Some("menuitemradio"));
        assert_eq!(attr(&h, rows[0], "aria-checked").as_deref(), Some("false"));

        on.set(true);
        assert_eq!(on_marks(&h), 2, "an app write marks the checkbox");
        assert_eq!(attr(&h, rows[0], "aria-checked").as_deref(), Some("true"));

        click(&h, rows[0]);
        assert!(!on.get(), "a click unchecks it");
        click(&h, rows[1]);
        assert_eq!(model.get(), 1, "a click selects the radio option");
        assert_eq!(attr(&h, rows[1], "aria-checked").as_deref(), Some("true"));
        assert_eq!(attr(&h, rows[2], "aria-checked").as_deref(), Some("false"));
        assert_eq!(on_marks(&h), 1);
    }
}
