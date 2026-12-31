//! `ContextMenu::render`: the portal, and the open and close requests.

use std::cell::Cell;
use std::rc::Rc;

use rinch_core::Signal;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::reactive::{Effect, untracked};

use super::ContextMenu;
use super::handle::{Bound, next_binding_id};
use super::placement::{DEFAULT_COLLISION_PADDING, OpenPoint, Spacers, arm_placement};
use crate::dropdown_menu::{
    MENU_CLOSE_ID_ATTR, register_menu_close_signal, unregister_menu_close_signal,
};

/// The class a `ContextMenuDropdown` carries: a first child carrying it is
/// the dropdown, not a target (a menu opened only through its handle).
const DROPDOWN_INNER_CLASS: &str = "rinch-context-menu__dropdown-inner";

impl ContextMenu {
    /// The portal's custom properties, from the props that publish one.
    fn portal_vars(&self) -> String {
        let mut vars = String::new();
        if let Some(z) = self.z_index {
            vars.push_str(&format!("--rinch-context-menu-z-index: {z}; "));
        }
        if let Some(w) = self.min_width {
            vars.push_str(&format!(
                "--rinch-context-menu-min-width: {}px; ",
                w.max(0.0)
            ));
        }
        if let Some(p) = self.collision_padding {
            vars.push_str(&format!(
                "--rinch-context-menu-collision-padding: {}px; ",
                p.max(0.0)
            ));
        }
        vars
    }

    pub(super) fn render_menu(
        &self,
        __scope: &mut RenderScope,
        children: &[NodeHandle],
    ) -> NodeHandle {
        let opened = self.opened;
        let controlled = self.opened_fn.is_some();
        let point = Signal::new(OpenPoint::default());
        // `true` while not closed by an item: a `DropdownMenuItem` closes its
        // menu by setting the signal registered under `MENU_CLOSE_ID_ATTR` to
        // `false` (#714), and the watcher below turns that into a close request.
        let close_req = Signal::new(true);
        let is_open: Rc<dyn Fn() -> bool> = match &self.opened_fn {
            Some(f) => f.clone(),
            None => Rc::new(move || opened.get()),
        };
        let pad = self
            .collision_padding
            .unwrap_or(DEFAULT_COLLISION_PADDING)
            .max(0.0);

        let root = rinch_macros::rsx! { div { class: "rinch-context-menu" } };

        // Portal — appended to body, outside every clip and stacking context of
        // the trigger.
        let body = __scope.body_handle();
        let portal = rinch_macros::rsx! { div { class: "rinch-context-menu__portal" } };
        // Overlay — covers the full viewport; a press on it is a press outside.
        let overlay = rinch_macros::rsx! { div { class: "rinch-context-menu__overlay" } };
        // Dropdown container — sibling of overlay so presses inside it don't
        // reach the overlay.
        let dropdown = rinch_macros::rsx! { div { class: "rinch-context-menu__dropdown" } };
        dropdown.set_attribute("role", "menu");
        crate::menu_nav::hold_press_focus(&dropdown);

        // A close request, from wherever: closes the menu (uncontrolled) and
        // tells the app (`on_close`). Nothing when it is not open.
        let request_close: Rc<dyn Fn()> = {
            let is_open = is_open.clone();
            let on_close = self.on_close.clone();
            Rc::new(move || {
                if !untracked(|| is_open()) {
                    return;
                }
                if !controlled && opened.is_alive() {
                    opened.set(false);
                }
                if let Some(cb) = &on_close {
                    cb.invoke();
                }
            })
        };

        // An open request at a point (the target's `contextmenu`, the handle's
        // `open_at`): refused when disabled, cancelled by `on_open`; from the
        // keyboard, the first item takes the focus.
        let request_open: Rc<dyn Fn(f32, f32, f32, f32) -> bool> = {
            let disabled = self.disabled;
            let on_open = self.on_open.clone();
            let is_open = is_open.clone();
            let dropdown = dropdown.clone();
            Rc::new(move |x, y, vw, vh| {
                if disabled || !point.is_alive() {
                    return false;
                }
                let from_keyboard = rinch_core::events::context_menu_from_keyboard();
                let granted = rinch_core::reactive::batch(|| {
                    if let Some(hook) = &on_open
                        && !hook.invoke(x, y)
                    {
                        return false;
                    }
                    point.set(OpenPoint { x, y, vw, vh });
                    close_req.set(true);
                    if !controlled {
                        opened.set(true);
                    }
                    true
                });
                if granted
                    && from_keyboard
                    && untracked(|| is_open())
                    && let Some(first) = crate::menu_nav::panel_items(&dropdown).into_iter().next()
                {
                    first.focus();
                }
                granted
            })
        };

        // The first child is the target, unless it is the dropdown itself (a menu
        // opened only through its handle). A disabled menu leaves the target
        // without a handler, so its `contextmenu` goes on to whatever else would
        // take it.
        let has_target = children
            .first()
            .is_some_and(|c| !crate::menu_nav::has_class(c, DROPDOWN_INNER_CLASS));
        if has_target {
            let target = &children[0];
            if !self.disabled {
                let request_open = request_open.clone();
                let open_on_menu_key = self.open_on_menu_key;
                let handler_id = __scope.register_handler(move || {
                    if rinch_core::events::context_menu_from_keyboard() && !open_on_menu_key {
                        return;
                    }
                    let ctx = rinch_core::events::get_click_context();
                    request_open(
                        ctx.mouse_x,
                        ctx.mouse_y,
                        ctx.viewport_width,
                        ctx.viewport_height,
                    );
                });
                target.set_attribute("data-oncontextmenu", &handler_id.0.to_string());
            }
            root.append_child(target);
        }

        // A left (or middle) press outside closes the menu and is consumed (#1093).
        {
            let request_close = request_close.clone();
            let id = __scope.register_handler(move || request_close());
            overlay.set_attribute("data-rid", &id.0.to_string());
            overlay.set_attribute(rinch_core::events::BACKDROP_ATTRIBUTE, "");
        }
        // A right press outside closes it too, and with `reopen_on_context_click`
        // goes on to what is under the point once the overlay is gone
        // (`events::repeat_press`): a target there opens its menu at the new
        // point. Taken as `contextmenu` (a right press offers that first), so the
        // backdrop's handler above does not also run.
        {
            let request_close = request_close.clone();
            let reopen = self.reopen_on_context_click;
            let id = __scope.register_handler(move || {
                request_close();
                if reopen && !rinch_core::events::context_menu_from_keyboard() {
                    rinch_core::events::repeat_press();
                }
            });
            overlay.set_attribute("data-oncontextmenu", &id.0.to_string());
        }

        // Stamped for this menu's whole lifetime (issue #714): a
        // `DropdownMenuItem` closes its menu by walking up from the clicked
        // button to the nearest ancestor carrying this attribute, resolved at
        // CLICK time rather than at the item's own render time, so an item
        // rendered later by a reactive block in the dropdown still closes this
        // menu. See `dropdown_menu::register_menu_close_signal`'s doc comment.
        let menu_close_id = register_menu_close_signal(close_req);
        dropdown.set_attribute(MENU_CLOSE_ID_ATTR, &menu_close_id.to_string());
        {
            let request_close = request_close.clone();
            let last = Cell::new(true);
            Effect::new(rinch_core::leftovers::runs_again(move || {
                let now = close_req.get();
                if last.replace(now) && !now {
                    untracked(|| request_close());
                    // Armed again, so the next item close is a new edge
                    // even when a controlled app kept the menu open.
                    if close_req.is_alive() {
                        close_req.set(true);
                        last.set(true);
                    }
                }
            }));
        }

        for child in children.iter().skip(usize::from(has_target)) {
            dropdown.append_child(child);
        }

        // The frame and spacers that keep the dropdown inside the viewport
        // (#1761, `placement`). Their static styles are the stylesheet's.
        let frame = rinch_macros::rsx! { div { class: "rinch-context-menu__frame" } };
        frame.set_attribute(rinch_core::events::SCROLL_LOCK_EXEMPT_ATTRIBUTE, "");
        let spacer = |scope: &mut RenderScope| {
            let s = scope.create_element("div");
            s.set_attribute("class", "rinch-context-menu__spacer");
            s
        };
        let v_head = spacer(__scope);
        let v_tail = spacer(__scope);
        let h_head = spacer(__scope);
        let h_tail = spacer(__scope);
        let line = __scope.create_element("div");
        line.set_attribute("class", "rinch-context-menu__line");
        line.append_child(&h_head);
        line.append_child(&dropdown);
        line.append_child(&h_tail);
        frame.append_child(&v_head);
        frame.append_child(&line);
        frame.append_child(&v_tail);
        portal.append_child(&overlay);
        portal.append_child(&frame);

        // Shown and hidden. The hide is inline, not only the stylesheet's: an
        // app without the component sheet must not get a viewport-wide overlay
        // eating every press. The custom properties ride on the same attribute.
        {
            let vars = self.portal_vars();
            let portal = portal.clone();
            let dropdown = dropdown.clone();
            let is_open = is_open.clone();
            __scope.create_effect(rinch_core::leftovers::runs_again(move || {
                if is_open() {
                    // A menu opened by the app's own state (controlled) arms the
                    // item close afresh too.
                    close_req.set(true);
                    portal.set_attribute("style", &vars);
                } else {
                    // A closing menu closes every submenu open in it (#2214).
                    crate::dropdown_menu_sub::close_subs_within(&dropdown);
                    portal.set_attribute("style", &format!("{vars}display: none;"));
                }
            }));
        }
        arm_placement(
            __scope,
            Spacers {
                frame: frame.clone(),
                dropdown: dropdown.clone(),
                v_head,
                v_tail,
                h_head,
                h_tail,
            },
            is_open.clone(),
            point,
            pad,
        );
        body.append_child(&portal);

        // Keys and Escape while open (#2170): `menu_nav::arm_menu_keys`.
        {
            let panel = dropdown.clone();
            let request_close = request_close.clone();
            crate::menu_nav::arm_menu_keys(
                __scope,
                dropdown.clone(),
                Rc::new(move || Some(panel.clone())),
                is_open.clone(),
                crate::menu_nav::MenuKeyOptions {
                    close_on_escape: self.close_on_escape,
                    keyboard_nav: self.keyboard_nav,
                    loop_focus: self.loop_focus,
                    typeahead: self.typeahead,
                    on_key: self.on_key.clone(),
                    close_on_focus_leave: false,
                },
                Some(Rc::new(move || request_close())),
            );
        }

        // Lend the handle to this render.
        let binding = self.handle.as_ref().map(|handle| {
            let id = next_binding_id();
            handle.bind(Bound {
                id,
                open: request_open.clone(),
                close: request_close.clone(),
                is_open: is_open.clone(),
            });
            (handle.clone(), id)
        });

        // Take the portal down with whatever built this menu.
        //
        // The portal hangs off `body`, outside the subtree this component was
        // rendered into — that is the whole point of a portal, and it is why
        // nothing reclaimed it. When the owning scope is disposed (a reactive
        // `for`/`if` rebuilding the row the menu belongs to, or the root
        // unmounting) the subtree under `root` goes and this node does not: its
        // handlers are deregistered with the scope and its signals are freed,
        // but the markup stays on `body`. An open menu was then left on screen
        // that neither acted nor closed.
        //
        // The ambient owner first, because that is the *rebuilding* one: a
        // reactive block pushes an owner per run and disposes it on the next,
        // and `RenderScope::on_cleanup` would instead tie the portal to the
        // whole root, which only a full unmount disposes. `on_cleanup` answers
        // `false` when there is no live ambient owner (a component built
        // straight at the root, outside any reactive block), and the root scope
        // is the right home for that case.
        //
        // The cleanup removes the node, drops the registry entry and takes the
        // handle back — it touches no signal: `opened` is freed by the same
        // disposal, so a "close it on the way out" write here would be dropped.
        let cleanup = {
            let portal = portal.clone();
            move || {
                unregister_menu_close_signal(menu_close_id);
                if let Some((handle, id)) = &binding {
                    handle.unbind(*id);
                }
                portal.discard();
            }
        };
        let cleanup = Rc::new(Cell::new(Some(cleanup)));
        let run = {
            let cleanup = cleanup.clone();
            move || {
                if let Some(f) = cleanup.take() {
                    f();
                }
            }
        };
        if !rinch_core::reactive::on_cleanup(run.clone()) {
            __scope.on_cleanup(run);
        }

        root
    }
}
