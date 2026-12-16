//! Opening and closing a submenu: its timers, the pointer over its panel
//! and the safe triangle, and the keyboard's open and close.

use super::*;

/// The panel the submenu's row sits in.
pub(super) fn parent_panel(sub: &Sub) -> Option<NodeHandle> {
    nearest_panel(&sub.root.parent_node()?)
}

pub(super) fn rect(node: &NodeHandle) -> Option<ElementBounds> {
    node.bounding_rect()
}

fn hit(r: Option<ElementBounds>, (x, y): (f32, f32)) -> bool {
    r.is_some_and(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
}

/// The submenus whose row sits in `sub`'s flyout, at any depth.
fn descendants(sub: &Sub) -> Vec<Rc<Sub>> {
    all_subs()
        .into_iter()
        .filter(|d| d.root.node_id() != sub.root.node_id() && contains(&sub.flyout, &d.root))
        .collect()
}

/// Row, flyout and open descendants' flyouts.
fn region_contains(sub: &Sub, p: (f32, f32)) -> bool {
    if hit(rect(&sub.trigger), p) {
        return true;
    }
    if !sub.is_open.get() {
        return false;
    }
    hit(rect(&sub.flyout), p)
        || descendants(sub)
            .iter()
            .any(|d| d.is_open.get() && hit(rect(&d.flyout), p))
}

fn in_triangle(sub: &Sub, p: (f32, f32)) -> bool {
    let (Some(a), Some(f)) = (sub.exit_point.get(), rect(&sub.flyout)) else {
        return false;
    };
    let edge = if has_class(&sub.root, LEFT_CLASS) {
        f.x + f.width
    } else {
        f.x
    };
    let b = (edge, f.y);
    let c = (edge, f.y + f.height);
    let sign = |p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| {
        (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
    };
    let d1 = sign(p, a, b);
    let d2 = sign(p, b, c);
    let d3 = sign(p, c, a);
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

pub(super) fn cancel(slot: &Cell<Option<TimeoutHandle>>) {
    if let Some(t) = slot.take() {
        clear_timeout(t);
    }
}

/// Open `sub`, closing its open siblings first.
pub(super) fn open(sub: &Rc<Sub>, focus_first: bool) {
    if sub.opts.disabled {
        return;
    }
    cancel(&sub.open_timer);
    cancel(&sub.close_timer);
    if !sub.is_open.get() {
        let panel = parent_panel(sub);
        for other in all_subs() {
            if other.root.node_id() != sub.root.node_id()
                && other.is_open.get()
                && parent_panel(&other).map(|p| p.node_id()) == panel.as_ref().map(|p| p.node_id())
            {
                close(&other, true);
            }
        }
        sub.is_open.set(true);
        sub.root.add_class(OPENED_CLASS);
        sub.trigger.set_attribute("aria-expanded", "true");
        install_panel_pointer(sub);
        let weak = Rc::downgrade(sub);
        let handle = rinch_core::reactive::unowned(|| {
            rinch_core::push_dismiss_handler(sub.root.doc_key(), move || {
                let Some(sub) = weak.upgrade() else {
                    return false;
                };
                if !sub.trigger.is_rendered() {
                    return false;
                }
                close(&sub, true);
                true
            })
        });
        *sub.dismiss.borrow_mut() = Some(handle);
        if sub.opened.is_alive() {
            sub.opened.set(true);
        }
    }
    if focus_first && let Some(first) = panel_items(&sub.flyout).into_iter().next() {
        first.focus();
    }
}

/// Close `sub` and every submenu open inside it. With `refocus`, a focus left
/// inside the flyout goes back to the row.
pub(super) fn close(sub: &Rc<Sub>, refocus: bool) {
    cancel(&sub.open_timer);
    cancel(&sub.close_timer);
    if !sub.is_open.get() {
        return;
    }
    for d in descendants(sub) {
        close(&d, refocus);
    }
    let focus_inside = refocus
        && sub
            .flyout
            .active_element()
            .is_some_and(|f| contains(&sub.flyout, &f));
    sub.is_open.set(false);
    sub.root.remove_class(OPENED_CLASS);
    sub.trigger.set_attribute("aria-expanded", "false");
    let released = sub.dismiss.borrow_mut().take();
    drop(released);
    if sub.opened.is_alive() {
        sub.opened.set(false);
    }
    if focus_inside {
        sub.trigger.focus();
    }
}

/// Close every open submenu inside `node` (a menu that is closing).
pub(crate) fn close_subs_within(node: &NodeHandle) {
    for sub in all_subs() {
        if sub.is_open.get() && contains(node, &sub.root) {
            close(&sub, false);
        }
    }
}

/// When `trigger` is a submenu's row, open it (focusing its first row when
/// `focus_first`) and answer `true`.
pub(crate) fn open_from_trigger(trigger: &NodeHandle, focus_first: bool) -> bool {
    let Some(root) = trigger.parent_node() else {
        return false;
    };
    match sub_for(&root) {
        Some(sub) if sub.trigger.node_id() == trigger.node_id() => {
            open(&sub, focus_first);
            true
        }
        _ => false,
    }
}

pub(super) fn arm_open(sub: &Rc<Sub>) {
    if sub.is_open.get() || sub.opts.disabled || !sub.opts.open_on_hover {
        return;
    }
    if sub.open_timer.get().is_some() {
        return;
    }
    if sub.opts.open_delay == 0 {
        open(sub, false);
        return;
    }
    let weak = Rc::downgrade(sub);
    let t = rinch_core::reactive::unowned(|| {
        set_timeout(sub.opts.open_delay, move || {
            if let Some(sub) = weak.upgrade() {
                sub.open_timer.set(None);
                if sub.on_row.get() {
                    open(&sub, false);
                }
            }
        })
    });
    sub.open_timer.set(Some(t));
}

fn arm_close(sub: &Rc<Sub>) {
    if !sub.is_open.get() || sub.close_timer.get().is_some() {
        return;
    }
    let check = |sub: &Rc<Sub>| {
        let still_here = LAST_POINTER
            .with(|p| p.get())
            .is_some_and(|p| region_contains(sub, p));
        if !still_here {
            close(sub, true);
        }
    };
    if sub.opts.close_delay == 0 {
        check(sub);
        return;
    }
    let weak = Rc::downgrade(sub);
    let t = rinch_core::reactive::unowned(|| {
        set_timeout(sub.opts.close_delay, move || {
            if let Some(sub) = weak.upgrade() {
                sub.close_timer.set(None);
                check(&sub);
            }
        })
    });
    sub.close_timer.set(Some(t));
}

/// The parent panel's pointer tracking, once per panel.
pub(super) fn install_panel_pointer(sub: &Sub) {
    let Some(panel) = parent_panel(sub) else {
        return;
    };
    let live = panel.get_attribute(PANEL_MARK).is_some()
        && panel
            .get_attribute("data-onmousemove")
            .and_then(|v| v.parse::<usize>().ok())
            .is_some_and(|id| rinch_core::events::has_click_handler(EventHandlerId(id)));
    if live {
        return;
    }
    let p = panel.clone();
    let id = rinch_core::events::register_handler(Rc::new(move || panel_pointer_moved(&p)));
    panel.set_attribute("data-onmousemove", &id.0.to_string());
    panel.set_attribute(PANEL_MARK, "");
}

fn panel_pointer_moved(panel: &NodeHandle) {
    let ctx = rinch_core::events::get_click_context();
    let p = (ctx.mouse_x, ctx.mouse_y);
    LAST_POINTER.with(|l| l.set(Some(p)));
    let subs: Vec<Rc<Sub>> = all_subs()
        .into_iter()
        .filter(|s| parent_panel(s).is_some_and(|pp| pp.node_id() == panel.node_id()))
        .collect();
    // An open submenu's triangle holds its siblings back too.
    let guarded = subs.iter().any(|s| {
        s.is_open.get() && s.opts.safe_triangle && !region_contains(s, p) && in_triangle(s, p)
    });
    for sub in &subs {
        let on_row = hit(rect(&sub.trigger), p);
        if on_row {
            sub.exit_point.set(Some(p));
        }
        if sub.is_open.get() {
            if region_contains(sub, p) || (sub.opts.safe_triangle && in_triangle(sub, p)) {
                cancel(&sub.close_timer);
            } else {
                arm_close(sub);
            }
        } else if on_row && !guarded {
            arm_open(sub);
        } else {
            cancel(&sub.open_timer);
        }
    }
}
