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
    any(freedesktop, target_os = "windows", not(feature = "native-menus"))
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
    any(freedesktop, target_os = "windows", not(feature = "native-menus"))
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
    freedesktop
))]
mod tests;

// ── The renderer with no desktop backend under it ───────────────────────────
//
// The suite above mounts the real stylesheet through `RinchDocument` and so
// needs `windowing`. These do not: they drive the renderer against rinch-core's
// headless document double, which is the configuration a `rinch-web` build
// compiles — `--no-default-features --features components,theme`. If the module
// ever re-acquires a dependency on muda, winit or rinch-dom, these stop
// compiling, which is the point of them.
#[cfg(test)]
mod portable_tests;
