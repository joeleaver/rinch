//! `<input type=range>` and `<input type=number>` step from the keyboard, as
//! Chrome's default actions step them (#3714), through the real key path.

use super::*;
use rinch_core::events::{InputCallback, register_input_handler};
use std::cell::{Cell, RefCell};

const VP: (u32, u32) = (800, 600);

struct Page {
    app: RinchApp,
    input: u64,
    heard: Rc<RefCell<Vec<String>>>,
}

/// A page with one `<input>` carrying `attrs` and an `oninput` and
/// `onchange` that log `input:<v>` and `change:<v>`.
fn page(attrs: &'static [(&'static str, &'static str)]) -> Page {
    let heard: Rc<RefCell<Vec<String>>> = Rc::default();
    let (hi, hc) = (heard.clone(), heard.clone());
    let oninput = register_input_handler(InputCallback::new(move |v: String| {
        hi.borrow_mut().push(format!("input:{v}"))
    }));
    let onchange = register_input_handler(InputCallback::new(move |v: String| {
        hc.borrow_mut().push(format!("change:{v}"))
    }));
    let id: Rc<Cell<u64>> = Rc::default();
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 2000px");
        let input = scope.create_element("input");
        input.set_attribute("style", "width: 200px; height: 30px");
        for (name, value) in attrs {
            input.set_attribute(name, value);
        }
        input.set_attribute("data-oninput", &oninput.0.to_string());
        input.set_attribute("data-onchange", &onchange.0.to_string());
        root.append_child(&input);
        id_in.set(input.node_id().0);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    Page {
        app,
        input: id.get(),
        heard,
    }
}

impl Page {
    fn key_with(&mut self, key: KeyCode, modifiers: Modifiers) {
        self.app.handle_event(
            PlatformEvent::KeyDown {
                key,
                logical_key: None,
                text: None,
                modifiers,
                repeat: KeyRepeat::Fresh,
            },
            VP,
            1.0,
        );
        self.app.handle_event(
            PlatformEvent::KeyUp {
                key,
                logical_key: None,
                modifiers,
            },
            VP,
            1.0,
        );
        self.app.resolve_and_repaint(800.0, 600.0);
    }

    fn key(&mut self, key: KeyCode) {
        self.key_with(key, Modifiers::default());
    }

    fn focus(&mut self) {
        self.app.focus_element_with_ring(self.input, true);
    }

    fn value(&self) -> Option<String> {
        let doc = self.app.doc.as_ref().unwrap();
        let d = doc.borrow();
        d.tree
            .get(self.input)
            .and_then(|n| n.attributes().get("value").map(str::to_owned))
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.heard.borrow_mut())
    }
}

#[test]
fn a_range_with_handlers_takes_node_focus_not_a_text_engine() {
    // Before #3714 its `data-oninput` made it a text field: the arrows moved
    // a caret and typing rewrote the number as text.
    let mut p = page(&[("type", "range")]);
    p.focus();
    assert_eq!(p.app.focus_target, FocusTarget::Node(p.input));
    assert!(p.app.focused_input_state.is_none());
}

#[test]
fn the_keys_step_a_range_and_fire_input_then_change() {
    let mut p = page(&[("type", "range"), ("min", "0"), ("max", "10")]);
    p.focus();
    p.key(KeyCode::ArrowUp);
    assert_eq!(p.value().as_deref(), Some("6"), "from the default, halfway");
    assert_eq!(p.take(), ["input:6", "change:6"]);
    p.key(KeyCode::ArrowLeft);
    p.key(KeyCode::ArrowDown);
    assert_eq!(p.value().as_deref(), Some("4"));
    p.key(KeyCode::PageUp);
    assert_eq!(p.value().as_deref(), Some("5"), "a tenth of the range");
    p.key(KeyCode::End);
    assert_eq!(p.value().as_deref(), Some("10"));
    p.take();
    // At the maximum a step changes nothing, and nothing fires.
    p.key(KeyCode::ArrowRight);
    assert_eq!(p.take(), Vec::<String>::new());
    p.key(KeyCode::Home);
    assert_eq!(p.value().as_deref(), Some("0"));
    assert_eq!(p.take(), ["input:0", "change:0"]);
}

#[test]
fn a_range_uses_its_keys_ahead_of_scrolling() {
    // The page scrolls, and Page Down is the input's, not the page's.
    let mut p = page(&[("type", "range"), ("value", "100")]);
    p.focus();
    p.key(KeyCode::PageDown);
    assert_eq!(p.value().as_deref(), Some("90"));
    assert!(!p.app.key_down_unused, "the range used the key");
}

#[test]
fn left_and_right_swap_in_a_right_to_left_range() {
    let mut p = page(&[("type", "range"), ("dir", "rtl")]);
    p.focus();
    p.key(KeyCode::ArrowRight);
    assert_eq!(p.value().as_deref(), Some("49"));
    p.key(KeyCode::ArrowLeft);
    p.key(KeyCode::ArrowLeft);
    assert_eq!(p.value().as_deref(), Some("51"));
}

#[test]
fn arrows_spin_a_number_and_commit_it() {
    let mut p = page(&[("type", "number"), ("value", "7"), ("step", "0.5")]);
    p.focus();
    assert_eq!(p.app.focus_target, FocusTarget::Input(p.input));
    p.key(KeyCode::ArrowUp);
    assert_eq!(p.value().as_deref(), Some("7.5"));
    assert_eq!(p.take(), ["input:7.5", "change:7.5"]);
    p.key(KeyCode::ArrowDown);
    p.key(KeyCode::ArrowDown);
    assert_eq!(p.value().as_deref(), Some("6.5"));
    p.take();
    // Committed at each step: the blur has no change left to report.
    p.app.set_focus_target(FocusTarget::None);
    assert_eq!(p.take(), Vec::<String>::new());
}

#[test]
fn a_number_starts_from_its_minimum_and_stops_at_its_maximum() {
    let mut p = page(&[("type", "number"), ("min", "5"), ("max", "6")]);
    p.focus();
    p.key(KeyCode::ArrowUp);
    assert_eq!(
        p.value().as_deref(),
        Some("5"),
        "an empty field steps into range"
    );
    p.key(KeyCode::ArrowUp);
    p.key(KeyCode::ArrowUp);
    assert_eq!(p.value().as_deref(), Some("6"));
    // Alt+ArrowDown is no step.
    p.key_with(
        KeyCode::ArrowDown,
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(p.value().as_deref(), Some("6"));
}

#[test]
fn a_read_only_number_does_not_step() {
    let mut p = page(&[("type", "number"), ("value", "3"), ("readonly", "")]);
    p.focus();
    p.key(KeyCode::ArrowUp);
    assert_eq!(p.value().as_deref(), Some("3"));
    assert_eq!(p.take(), Vec::<String>::new());
}

/// The step counts from the default value, the `value` the app wrote, which
/// neither a step nor typing moves (Blink's `FindStepBase`).
#[test]
fn steps_count_from_the_value_the_app_wrote() {
    let mut p = page(&[("type", "range"), ("value", "5"), ("step", "10")]);
    p.focus();
    p.key(KeyCode::ArrowUp);
    p.key(KeyCode::ArrowUp);
    assert_eq!(p.value().as_deref(), Some("25"));

    let mut p = page(&[("type", "number"), ("value", "0"), ("step", "5")]);
    p.focus();
    p.app
        .handle_input_edit_command(rinch_editable::EditCommand::SelectAll);
    p.app.handle_text_input("7");
    p.key(KeyCode::ArrowUp);
    assert_eq!(
        p.value().as_deref(),
        Some("10"),
        "7 snaps up to the step from 0"
    );
}
