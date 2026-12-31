//! Keyboard: lifting, moving and dropping an item by key.

use super::*;

/// An arrow, as a direction on screen: (dx, dy).
pub(super) fn arrow(key: &str) -> Option<(i32, i32)> {
    match key {
        "ArrowUp" => Some((0, -1)),
        "ArrowDown" => Some((0, 1)),
        "ArrowLeft" => Some((-1, 0)),
        "ArrowRight" => Some((1, 0)),
        _ => None,
    }
}

fn center(b: &ElementBounds) -> (f32, f32) {
    (b.x + b.width / 2.0, b.y + b.height / 2.0)
}

/// The nearest list of the group from `from` in direction `dir`, by on-screen
/// boxes; without boxes, the previous or next in document order. Disabled
/// lists and lists inside a carried item are not places.
pub(super) fn neighbour(
    from: &ListConfig,
    dir: (i32, i32),
    keys: &[String],
) -> Option<Rc<ListConfig>> {
    let lists: Vec<Rc<ListConfig>> = lists_of_group(&from.group, from.node.doc_key())
        .into_iter()
        .filter(|c| c.id == from.id || (!c.disabled && !inside_carried(&c.node, &from.group, keys)))
        .collect();
    let at = lists.iter().position(|c| c.id == from.id)?;
    let Some(here) = from.node.bounding_rect() else {
        let forward = dir.0 + dir.1 > 0;
        return if forward {
            lists.get(at + 1).cloned()
        } else {
            at.checked_sub(1).map(|i| lists[i].clone())
        };
    };
    let (hx, hy) = center(&here);
    let mut best: Option<(f32, Rc<ListConfig>)> = None;
    for cfg in &lists {
        if cfg.id == from.id {
            continue;
        }
        let Some(b) = cfg.node.bounding_rect() else {
            continue;
        };
        if b.width <= 0.0 && b.height <= 0.0 {
            continue;
        }
        let (cx, cy) = center(&b);
        let (along, across) = if dir.0 != 0 {
            ((cx - hx) * dir.0 as f32, (cy - hy).abs())
        } else {
            ((cy - hy) * dir.1 as f32, (cx - hx).abs())
        };
        if along <= 1.0 {
            continue;
        }
        let score = along + 2.0 * across;
        if best.as_ref().is_none_or(|(s, _)| score < *s) {
            best = Some((score, cfg.clone()));
        }
    }
    best.map(|(_, c)| c)
}

/// Lift `item` for a keyboard move.
pub(super) fn lift(item: &NodeHandle, key: &str) {
    if !begin(item, key, true) {
        return;
    }
    let Some(cfg) = list_of(item) else {
        return;
    };
    let keys = active_keys();
    let home = items_of(&cfg.node)
        .iter()
        .take_while(|(_, k)| *k != key)
        .filter(|(_, k)| !keys.contains(k))
        .count();
    let entry = focus_leave_entry(item);
    ACTIVE.with(|a| {
        if let Some(a) = a.borrow_mut().as_mut() {
            a.lift = Some(Lift {
                list_id: cfg.id.clone(),
                slot: home,
                _keys: Some(entry),
            });
        }
    });
    publish();
    let label = label_of(item, key);
    announce(&format!(
        "Picked up {label}. Use the arrow keys to move it, the same key to drop it, \
         Escape to cancel."
    ));
}

/// A key entry (taking no key) whose focus-leave cancels the lift of `item`:
/// the focus is on another element, the user pressed something that takes no
/// focus, or the window lost the keyboard. A focus that fell to nothing without
/// a press is a redraw's, which took the lifted item away or moved it: the lift
/// goes on ([`fell`]).
pub(super) fn focus_leave_entry(item: &NodeHandle) -> DismissHandle {
    let owner = item.clone();
    rinch_core::push_widget_key_handler(
        item,
        |_| false,
        move || {
            let Some(source) = lifted_item() else { return };
            let Some(focus) = focused_element(&owner) else {
                if owner.unfocused_press().is_some() {
                    cancel_lift(true);
                } else if checks_run() {
                    rinch_core::unowned(|| set_timeout(0, fell));
                }
                return;
            };
            // On the item as drawn now, which this entry is not the entry of:
            // still the lift's. On this entry's own item, only a window blur
            // calls it.
            if holds(&source, &focus) && !holds(&owner, &focus) {
                return;
            }
            cancel_lift(true);
        },
    )
}

/// The lift's item as drawn now, if a lift is under way.
fn lifted_item() -> Option<NodeHandle> {
    ACTIVE.with(|a| {
        a.borrow()
            .as_ref()
            .filter(|a| a.lift.is_some())
            .map(|a| a.source.clone())
    })
}

/// Whether `node` is `item` or inside it.
fn holds(item: &NodeHandle, node: &NodeHandle) -> bool {
    std::iter::successors(Some(node.clone()), |n| n.parent_node())
        .any(|n| n.node_id() == item.node_id())
}

/// The focus fell from the lifted item to nothing, and the tree has settled
/// since: the item hears the lift's keys only with the focus, so it gets it
/// back if it is still drawn. One taken away gets it when it is drawn again
/// (`adopt`).
fn fell() {
    let Some(source) = lifted_item() else { return };
    if source.is_connected()
        && focused_element(&source).is_none()
        && source.unfocused_press().is_none()
    {
        focus_item(&source);
    }
}

fn label_of(item: &NodeHandle, key: &str) -> String {
    item.get_attribute("data-sortable-label")
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| key.to_string())
}

/// Say `text` in the live region of the drag's source list, as it is drawn
/// now (a re-render of its lane gives it a new region), and say it even when
/// it repeats the last (an alternating trailing no-break space changes it).
fn announce(text: &str) {
    let region = ACTIVE.with(|a| {
        a.borrow().as_ref().map(|a| {
            list_by_id(&a.group, &a.from_list, a.doc)
                .map_or_else(|| a.from.live.clone(), |c| c.live.clone())
        })
    });
    if let Some(region) = region {
        announce_in(&region, text);
    }
}

fn announce_in(region: &NodeHandle, text: &str) {
    // The same sentence twice in a row (an arrow at the end of the lists) is
    // a change a screen reader still hears: a trailing no-break space, on
    // every other repeat.
    let current = region.text_content().unwrap_or_default();
    let text = if current.trim_end_matches('\u{a0}') == text && !current.ends_with('\u{a0}') {
        format!("{text}\u{a0}")
    } else {
        text.to_string()
    };
    region.set_text(&text);
}

/// The list a keyboard lift's caret is in, as drawn now.
fn lift_list() -> Option<(Rc<ListConfig>, usize)> {
    let (group, doc, list_id, slot) = ACTIVE.with(|a| {
        let a = a.borrow();
        let a = a.as_ref()?;
        let lift = a.lift.as_ref()?;
        Some((a.group.clone(), a.doc, lift.list_id.clone(), lift.slot))
    })?;
    Some((list_by_id(&group, &list_id, doc)?, slot))
}

/// Move a keyboard lift one step in `dir`.
fn move_lift(dir: (i32, i32)) {
    let Some((cfg, slot)) = lift_list() else {
        return;
    };
    let keys = active_keys();
    let len = rest_of(&cfg.node, &keys).0.len();
    let slot = slot.min(len);
    // Whether the arrow points toward larger coordinates, and along the list;
    // `forward`, whether it points along the list's flow.
    let (positive, along) = match cfg.axis {
        SortAxis::Vertical => (dir.1 > 0, dir.0 == 0),
        SortAxis::Horizontal => (dir.0 > 0, dir.1 == 0),
    };
    let forward = positive == runs_forward(&cfg);
    let (cfg, slot) = if along && forward && slot < len {
        (cfg, slot + 1)
    } else if along && !forward && slot > 0 {
        (cfg, slot - 1)
    } else if let Some(next) = neighbour(&cfg, dir, &keys) {
        let next_len = rest_of(&next.node, &keys).0.len();
        let slot = if along {
            // Entered at the edge the arrow crosses: the next list's start or
            // end, whichever way it runs.
            let enters_forward = positive == (next.axis != cfg.axis || runs_forward(&next));
            if enters_forward { 0 } else { next_len }
        } else {
            slot.min(next_len)
        };
        (next, slot)
    } else {
        (cfg, slot)
    };
    ACTIVE.with(|a| {
        if let Some(lift) = a.borrow_mut().as_mut().and_then(|a| a.lift.as_mut()) {
            lift.list_id = cfg.id.clone();
            lift.slot = slot;
        }
    });
    offer_slot(&cfg, slot);
    describe_lift(&cfg, slot);
}

/// Scroll the caret into view and announce where the lift is.
fn describe_lift(cfg: &ListConfig, slot: usize) {
    let (label, verdict, mark) = ACTIVE.with(|a| {
        let a = a.borrow();
        let Some(a) = a.as_ref() else {
            return (String::new(), None, None);
        };
        let label = label_of(&a.source, &a.source_key);
        let label = if a.keys.len() > 1 {
            format!("{label} and {} more", a.keys.len() - 1)
        } else {
            label
        };
        let offer = a.offer.as_ref();
        (
            label,
            offer.map(|o| o.verdict.clone()),
            offer.map(|o| o.mark.clone()),
        )
    });
    if let Some(mark) = &mark {
        mark.node().scroll_into_view();
    }
    let list = cfg.name();
    let text = match verdict {
        None => format!("{label}: back where it was."),
        Some(SortVerdict::Accept) => format!("{label}: {list}, position {}.", slot + 1),
        Some(SortVerdict::Refuse(reason)) => {
            format!(
                "{label}: {list}, position {}. Cannot drop here. {reason}",
                slot + 1
            )
        }
    };
    announce(&text);
}

/// Drop a keyboard lift where its caret is: settled and judged again first.
fn drop_lift() {
    let Some((group, doc, first, holder)) = ACTIVE.with(|a| {
        let a = a.borrow();
        let a = a.as_ref()?;
        a.lift.as_ref()?;
        Some((
            a.group.clone(),
            a.doc,
            a.keys.first().cloned(),
            a.source.clone(),
        ))
    }) else {
        return;
    };
    let delivered = settle();
    match &delivered {
        Some((cfg, mv)) => announce(&format!(
            "Dropped in {}, position {}.",
            cfg.name(),
            mv.place.index + 1
        )),
        None => announce("Not moved."),
    }
    end_active();
    let Some((cfg, mv)) = delivered else {
        return;
    };
    let cfg_id = Some(cfg.id.clone());
    // Read before the app's handler can redraw the list: its order at the
    // drop, the order the drop asks for (every carried key, not the first
    // alone), and the node the item is in it, if it is there (a drop within
    // one list). The list stays as it was until the app applies the drop,
    // which may be later.
    let landing = first
        .as_ref()
        .map(|first| Landing::at_drop(&cfg.node, &mv, first));
    if let Some(cb) = cfg.ondrop.clone() {
        cb.invoke(mv);
    }
    // The app re-renders from its data — in this handler's batch, or later —
    // and the moved item (a new node, when it changed lists or the app drew
    // it again) takes the focus back once the list shows the drop applied.
    if let (Some(first), Some(landing)) = (first, landing) {
        request_drop_focus(doc, group, first, cfg_id, landing, &holder);
    }
}

/// Cancel a keyboard lift (`focus_left`: the focus moved away).
fn cancel_lift(focus_left: bool) {
    let lifted = ACTIVE.with(|a| a.borrow().as_ref().is_some_and(|a| a.lift.is_some()));
    if !lifted {
        return;
    }
    if !focus_left {
        announce("Cancelled. Not moved.");
    }
    end_active();
}

/// An item's `onkeydown`.
pub(super) fn item_key(item: &NodeHandle, key: &str, ev: &KeyEventData) -> bool {
    if ev.kind != rinch_core::events::KeyEventKind::Down {
        return false;
    }
    // Only for the item itself: a key in a field or a button inside it is
    // that control's. The event names its target where the backend knows it;
    // else the document's focus.
    let elsewhere = match ev.target {
        Some(target) => target != item.node_id(),
        None => item
            .active_element()
            .is_some_and(|f| f.node_id() != item.node_id()),
    };
    if elsewhere {
        return false;
    }
    let Some(cfg) = list_of(item) else {
        return false;
    };
    let lifted_here = ACTIVE.with(|a| {
        a.borrow()
            .as_ref()
            .is_some_and(|a| a.lift.is_some() && a.source.node_id() == item.node_id())
    });
    let modified = ev.ctrl || ev.alt || ev.meta;
    let activate = cfg.is_lift_key(ev) && !modified;
    if lifted_here {
        if let Some(dir) = arrow(&ev.key) {
            move_lift(dir);
            return true;
        }
        if activate {
            drop_lift();
            return true;
        }
        if ev.key == "Escape" {
            cancel_lift(false);
            return true;
        }
        if ev.key == "Tab" {
            cancel_lift(false);
        }
        return false;
    }
    let pointer_drag = ACTIVE.with(|a| {
        a.borrow()
            .as_ref()
            .is_some_and(|a| a.lift.is_none() && !a.source_gone)
    });
    // Only a `keyboard` list's lift keys lift (#3062): elsewhere they are the
    // app's. A lift under way goes on above whatever the list says now.
    if activate && cfg.keyboard && !pointer_drag && !ev.shift && !cfg.disabled {
        lift(item, key);
        return ACTIVE.with(|a| a.borrow().is_some());
    }
    false
}
