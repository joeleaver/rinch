//! `Textarea::autosize` sizes the control by its text (#3203): it writes
//! `field-sizing: content` and a `min_rows` floor, and nothing without it.
//!
//! The layout proof — wrapped lines grow the box, past `max_rows` it scrolls —
//! is `rinch`'s `app::textarea_autosize_3203_tests`, under the real
//! stylesheets. This mock-backed check pins that the prop reaches the styles.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_components::textarea::Textarea;
use rinch_core::Component;
use rinch_core::dom::traits::DomTree;
use rinch_core::dom::{RenderScope, mock::MockDomDocument};

use crate::common::find_by_class;

/// The control's inline `style` for `textarea`.
fn style_of(textarea: Textarea) -> String {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let root = textarea.render(&mut scope, &[]);
    let field = find_by_class(&root, "rinch-textarea__input").expect("the control renders");
    field.get_attribute("style").unwrap_or_default()
}

/// With `autosize`, the control is content-sized and floored at `min_rows`
/// lines in the terms `max_rows` caps it with.
#[test]
fn autosize_sizes_the_field_by_its_content_from_min_rows() {
    let style = style_of(Textarea {
        autosize: true,
        min_rows: Some(3),
        ..Default::default()
    });
    assert!(style.contains("field-sizing: content"), "{style:?}");
    assert!(
        style.contains("min-height: calc(1.2em * 3 + 2 * var(--rinch-spacing-sm) + 2px)"),
        "{style:?}"
    );
}

/// The floor defaults to two lines, and never exceeds `max_rows` (a
/// `min-height` would beat the cap).
#[test]
fn the_floor_defaults_to_two_rows_and_stays_under_max_rows() {
    let style = style_of(Textarea {
        autosize: true,
        ..Default::default()
    });
    assert!(style.contains("min-height: calc(1.2em * 2 "), "{style:?}");
    let style = style_of(Textarea {
        autosize: true,
        min_rows: Some(20),
        max_rows: Some(6),
        ..Default::default()
    });
    assert!(style.contains("min-height: calc(1.2em * 6 "), "{style:?}");
    assert!(style.contains("max-height: calc(1.2em * 6 "), "{style:?}");
}

/// Without `autosize` the control keeps its `rows` sizing: no
/// `field-sizing`, no floor.
#[test]
fn without_autosize_the_field_is_rows_sized() {
    let style = style_of(Textarea {
        min_rows: Some(3),
        ..Default::default()
    });
    assert!(!style.contains("field-sizing"), "{style:?}");
    assert!(!style.contains("min-height"), "{style:?}");
}
