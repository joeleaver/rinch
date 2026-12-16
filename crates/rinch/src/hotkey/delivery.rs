//! Delivery of a backend's reports to the hotkeys' callbacks, on the main thread.

use super::*;

/// Run on the main thread: hand a report to its hotkey's callbacks.
pub(crate) fn deliver(bk: BindingKey, r: Report) {
    let key = bk & HANDLE_MASK;
    let generation = bk >> GENERATION_SHIFT;
    let found = REGISTRY.with(|reg| {
        let reg = reg.borrow();
        reg.get(&key)
            .filter(|e| e.generation == generation)
            .map(|e| {
                (
                    e.id.clone(),
                    e.cb.clone(),
                    e.on_binding.clone(),
                    e.owner.clone(),
                    e.frame,
                )
            })
    });
    let Some((id, cb, on_binding, owner, frame)) = found else {
        return; // unregistered or rebound since the backend saw it
    };
    if let Some(o) = &owner
        && !o.is_alive()
    {
        unregister_key(key);
        return;
    }
    let _frame = frame.enter();
    let run = |f: &dyn Fn()| {
        rinch_core::reactive::batch(|| match &owner {
            Some(o) => o.run(|| untracked_handler(f)),
            None => unowned(|| untracked_handler(f)),
        })
    };
    let (r, chorded) = match r {
        Report::ChordedRelease => (Report::State(HotkeyState::Released), true),
        other => (other, false),
    };
    match r {
        Report::State(state) => {
            let was = REGISTRY.with(|reg| {
                reg.borrow_mut()
                    .get_mut(&key)
                    .map(|e| std::mem::replace(&mut e.pressed, state == HotkeyState::Pressed))
            });
            if was == Some(state == HotkeyState::Pressed) {
                return; // a repeat of the state already delivered
            }
            let ev = HotkeyEvent { state, id, chorded };
            run(&|| cb(&ev));
        }
        Report::ChordedRelease => unreachable!("mapped above"),
        Report::Binding(b) => {
            REGISTRY.with(|reg| {
                if let Some(e) = reg.borrow_mut().get_mut(&key) {
                    e.binding = b.clone();
                }
            });
            if let Some(on) = on_binding {
                run(&|| on(&b));
            }
        }
    }
}
