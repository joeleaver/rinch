//! A disabled `Checkbox`, `Radio` or `Switch` has no click handler on its
//! label (#3683): the label's handler toggled it from the pointer and from a screen reader's
//! `Click`, though its `<input disabled>` takes no activation.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_components::{Checkbox, Radio, Switch};
use rinch_core::dom::traits::DomTree;
use rinch_core::dom::{RenderScope, mock::MockDomDocument};
use rinch_core::{Callback, Component};

/// The `data-rid` on the label `control` renders.
fn rid(control: impl Component) -> Option<String> {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    control.render(&mut scope, &[]).get_attribute("data-rid")
}

fn each(disabled: bool) -> [Option<String>; 3] {
    let cb = || Some(Callback::new(|| {}));
    [
        rid(Checkbox {
            label: "Accept".into(),
            disabled,
            onchange: cb(),
            ..Default::default()
        }),
        rid(Radio {
            label: "One".into(),
            disabled,
            onchange: cb(),
            ..Default::default()
        }),
        rid(Switch {
            label: "Wi-Fi".into(),
            disabled,
            onchange: cb(),
            ..Default::default()
        }),
    ]
}

#[test]
fn a_disabled_toggles_label_takes_no_click() {
    assert!(
        each(false).iter().all(Option::is_some),
        "an enabled one is clicked"
    );
    assert_eq!(each(true), [None, None, None]);
}
