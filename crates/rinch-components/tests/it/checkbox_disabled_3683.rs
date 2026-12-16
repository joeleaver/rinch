//! A disabled `Checkbox` has no click handler on its label (#3683): the
//! label's handler toggled it from the pointer and from a screen reader's
//! `Click`, though its `<input disabled>` takes no activation.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_components::Checkbox;
use rinch_core::dom::traits::DomTree;
use rinch_core::dom::{RenderScope, mock::MockDomDocument};
use rinch_core::{Callback, Component};

fn render(disabled: bool) -> Option<String> {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let label = Checkbox {
        label: "Accept".into(),
        disabled,
        onchange: Some(Callback::new(|| {})),
        ..Default::default()
    }
    .render(&mut scope, &[]);
    label.get_attribute("data-rid")
}

#[test]
fn a_disabled_checkboxs_label_takes_no_click() {
    assert!(render(false).is_some(), "an enabled one is clicked");
    assert_eq!(render(true), None);
}
