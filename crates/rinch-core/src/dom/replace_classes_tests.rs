//! [`NodeHandle::replace_classes`] (#3389): the result of removing one class
//! list and adding another one class at a time, written once or not at all.

use super::*;
use mock::MockDomDocument;

fn div_with(class: Option<&str>) -> (Rc<RefCell<MockDomDocument>>, NodeHandle) {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());
    let div = scope.create_element("div");
    if let Some(class) = class {
        div.set_class(class);
    }
    (doc, div)
}

/// What the one-by-one calls leave, as the reference.
fn one_by_one(class: Option<&str>, old: &str, new: &str) -> Option<String> {
    let (_doc, div) = div_with(class);
    for c in old.split_whitespace() {
        div.remove_class(c);
    }
    for c in new.split_whitespace() {
        div.add_class(c);
    }
    div.get_attribute("class")
}

/// Every starting attribute (absent, empty, padded, holding some of the
/// classes or others) against every pair of lists, including the same list
/// twice, the empty list, a reorder and a list with a class repeated.
#[test]
fn it_leaves_what_the_one_by_one_calls_leave() {
    let starts = [
        None,
        Some(""),
        Some("  "),
        Some("card raised"),
        Some("raised card"),
        Some("own card"),
        Some("own  card   raised "),
        Some("x"),
    ];
    let lists = [
        "",
        "card",
        "card raised",
        "raised card",
        "card card",
        "own",
        "y z",
    ];
    for start in starts {
        for old in lists {
            for new in lists {
                let (_doc, div) = div_with(start);
                div.replace_classes(old, new);
                assert_eq!(
                    div.get_attribute("class"),
                    one_by_one(start, old, new),
                    "start {start:?}, {old:?} -> {new:?}"
                );
            }
        }
    }
}

/// The write is the evidence, not the string: an unchanged list writes
/// nothing, a changed one writes once however many classes moved.
#[test]
fn it_writes_once_and_not_at_all_when_nothing_changes() {
    let (doc, div) = div_with(Some("own card raised"));
    let writes = |f: &dyn Fn()| {
        let before = doc.borrow().__op_counts();
        f();
        doc.borrow().__op_counts().since(before).attribute_writes
    };
    assert_eq!(
        writes(&|| div.replace_classes("card raised", "card raised")),
        0
    );
    assert_eq!(
        writes(&|| div.replace_classes("card raised", "flat wide")),
        1
    );
    assert_eq!(div.get_attribute("class").as_deref(), Some("own flat wide"));
    // The positive control for the first line: the one-by-one calls write
    // for an unchanged list (each class off, then on again).
    assert!(
        writes(&|| {
            for c in ["flat", "wide"] {
                div.remove_class(c);
            }
            for c in ["flat", "wide"] {
                div.add_class(c);
            }
        }) > 0
    );
    // Absent and nothing to add: no attribute appears.
    let (_doc, bare) = div_with(None);
    bare.replace_classes("card", "");
    assert_eq!(bare.get_attribute("class"), None);
}
