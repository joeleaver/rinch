//! A `Select` option whose value is `""` is a real selection (issue #3132).
//!
//! The trigger used to treat an empty selected value as "nothing selected"
//! before it looked the value up, so a "(no parent)" option with the value
//! `""` was never shown: the trigger showed the placeholder (styled as one),
//! or nothing. A native `<select>` shows that option's label. What is pinned
//! here, on the mock (the trigger's text is computed in the component, the
//! same code on both backends):
//!
//! - `""` with an option of value `""` shows that option's label, without the
//!   placeholder class, and marks the option selected;
//! - `""` with no such option still shows the placeholder, with its class
//!   (the other side of the line — it must not move);
//! - picking the `""` option, and a `value_fn` moving to `""`, both show its
//!   label.
//!
//! Every fixture sets a placeholder that differs from the empty option's
//! label, so showing the placeholder cannot pass for showing the label.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_components::select::{Select, SelectOption};
use rinch_core::dom::traits::DomTree;
use rinch_core::dom::{NodeHandle, RenderScope, mock::MockDomDocument};
use rinch_core::events::{EventHandlerId, dispatch_event};
use rinch_core::{Component, InputCallback, Signal};

use crate::common::{collect_by_class, find_by_class, has_class};

const PLACEHOLDER: &str = "Pick a parent";
const PLACEHOLDER_CLASS: &str = "rinch-select__display--placeholder";

fn parents() -> Vec<SelectOption> {
    vec![
        SelectOption::new("12", "About"),
        SelectOption::new("", "(no parent)"),
        SelectOption::new("14", "Contact"),
    ]
}

struct Mounted {
    _doc: Rc<RefCell<MockDomDocument>>,
    _scope: RenderScope,
    root: NodeHandle,
    picks: Rc<RefCell<Vec<String>>>,
}

fn mount(select: Select) -> Mounted {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let picks = Rc::new(RefCell::new(Vec::new()));
    let sink = picks.clone();
    let select = Select {
        placeholder: PLACEHOLDER.to_string(),
        onchange: Some(InputCallback::new(move |v: String| {
            sink.borrow_mut().push(v)
        })),
        ..select
    };
    let root = select.render(&mut scope, &[]);
    scope.parent().append_child(&root);
    Mounted {
        _doc: doc,
        _scope: scope,
        root,
        picks,
    }
}

impl Mounted {
    fn display(&self) -> NodeHandle {
        find_by_class(&self.root, "rinch-select__display").unwrap()
    }

    fn shown(&self) -> String {
        self.display()
            .children()
            .first()
            .and_then(|t| t.text_content())
            .unwrap_or_default()
    }

    fn placeholder_styled(&self) -> bool {
        has_class(&self.display(), PLACEHOLDER_CLASS)
    }

    fn options(&self) -> Vec<NodeHandle> {
        let mut out = Vec::new();
        collect_by_class(&self.root, "rinch-select__option", &mut out);
        out
    }

    /// The `aria-selected` of every option, in order.
    fn selected(&self) -> Vec<bool> {
        self.options()
            .iter()
            .map(|o| o.get_attribute("aria-selected").as_deref() == Some("true"))
            .collect()
    }

    fn click_option(&self, i: usize) {
        let id = self.options()[i]
            .get_attribute("data-rid")
            .expect("an option carries a handler")
            .parse()
            .unwrap();
        dispatch_event(EventHandlerId(id));
    }
}

#[test]
fn empty_value_shows_the_label_of_the_option_whose_value_is_empty() {
    let m = mount(Select {
        value: String::new(),
        data: parents(),
        ..Default::default()
    });
    assert_eq!(m.shown(), "(no parent)");
    assert!(
        !m.placeholder_styled(),
        "a real selection is not styled as the placeholder"
    );
    assert_eq!(m.selected(), [false, true, false]);
}

#[test]
fn empty_value_with_no_empty_option_still_shows_the_placeholder() {
    let m = mount(Select {
        value: String::new(),
        data: vec![
            SelectOption::new("12", "About"),
            SelectOption::new("14", "Contact"),
        ],
        ..Default::default()
    });
    assert_eq!(m.shown(), PLACEHOLDER);
    assert!(m.placeholder_styled());
    assert_eq!(m.selected(), [false, false]);
}

#[test]
fn picking_the_empty_option_shows_its_label_and_reports_the_empty_value() {
    let m = mount(Select {
        value: "12".to_string(),
        data: parents(),
        ..Default::default()
    });
    assert_eq!(m.shown(), "About", "precondition");
    m.click_option(1);
    assert_eq!(*m.picks.borrow(), [String::new()]);
    assert_eq!(m.shown(), "(no parent)");
    assert!(!m.placeholder_styled());
    assert_eq!(m.selected(), [false, true, false]);
}

#[test]
fn value_fn_moving_to_empty_shows_the_empty_options_label() {
    let parent = Signal::new("12".to_string());
    let m = mount(Select {
        value_fn: Some(Rc::new(move || parent.get())),
        data: parents(),
        ..Default::default()
    });
    assert_eq!(m.shown(), "About", "precondition");
    parent.set(String::new());
    assert_eq!(m.shown(), "(no parent)");
    assert!(!m.placeholder_styled());
    // And back: the label follows, the placeholder never shows.
    parent.set("14".to_string());
    assert_eq!(m.shown(), "Contact");
    assert!(!m.placeholder_styled());
}
