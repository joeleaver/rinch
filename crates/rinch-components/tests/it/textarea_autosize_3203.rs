//! `Textarea::autosize` sizes the control by its text (#3203): it writes
//! `field-sizing: content` and a `min_rows` floor (a line bound since
//! #3264), and nothing without it.
//!
//! The layout proof — wrapped lines grow the box, past `max_rows` it scrolls —
//! is `rinch`'s `app::tests::textarea_autosize_3203_tests`, under the real
//! stylesheets. This mock-backed check pins that the prop reaches the styles.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_components::textarea::Textarea;
use rinch_core::Component;
use rinch_core::dom::line_bounds::{MAX_LINES_ATTR, MIN_LINES_ATTR};
use rinch_core::dom::traits::DomTree;
use rinch_core::dom::{RenderScope, mock::MockDomDocument};

use crate::common::find_by_class;

/// The control's inline `style`, and its `(min, max)` line bounds.
fn rendered(textarea: Textarea) -> (String, Option<String>, Option<String>) {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let root = textarea.render(&mut scope, &[]);
    let field = find_by_class(&root, "rinch-textarea__input").expect("the control renders");
    (
        field.get_attribute("style").unwrap_or_default(),
        field.get_attribute(MIN_LINES_ATTR),
        field.get_attribute(MAX_LINES_ATTR),
    )
}

/// With `autosize`, the control is content-sized and floored at `min_rows`
/// lines, written as a line bound and not as an inline `min-height` (#3264):
/// one in the stylesheet's default padding was too tall for a restyled
/// field and beat the app's own `min-height`.
#[test]
fn autosize_sizes_the_field_by_its_content_from_min_rows() {
    let (style, min, max) = rendered(Textarea {
        autosize: true,
        min_rows: Some(3),
        ..Default::default()
    });
    assert!(style.contains("field-sizing: content"), "{style:?}");
    assert!(!style.contains("min-height"), "{style:?}");
    assert_eq!(min.as_deref(), Some("3"));
    assert_eq!(max, None);
}

/// The floor defaults to two lines, and never exceeds `max_rows`.
#[test]
fn the_floor_defaults_to_two_rows_and_stays_under_max_rows() {
    let (_, min, _) = rendered(Textarea {
        autosize: true,
        ..Default::default()
    });
    assert_eq!(min.as_deref(), Some("2"));
    let (style, min, max) = rendered(Textarea {
        autosize: true,
        min_rows: Some(20),
        max_rows: Some(6),
        ..Default::default()
    });
    assert_eq!(min.as_deref(), Some("6"));
    assert_eq!(max.as_deref(), Some("6"));
    assert!(!style.contains("max-height"), "{style:?}");
}

/// Without `autosize` the control keeps its `rows` sizing: no
/// `field-sizing`, no floor.
#[test]
fn without_autosize_the_field_is_rows_sized() {
    let (style, min, _) = rendered(Textarea {
        min_rows: Some(3),
        ..Default::default()
    });
    assert!(!style.contains("field-sizing"), "{style:?}");
    assert!(!style.contains("min-height"), "{style:?}");
    assert_eq!(min, None);
}
