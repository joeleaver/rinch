//! Ordered list numbers CommonMark can read back (#3199).

use super::*;

/// An ordered list starting at `start`, one paragraph item per text.
fn ordered(schema: &Schema, start: i64, items: &[&str]) -> Node {
    let items = items
        .iter()
        .map(|text| {
            let p = para(schema, vec![t(schema, text, &[])]);
            node(schema, "list_item", Attrs::new(), vec![p])
        })
        .collect();
    let attrs = Attrs::from_iter([("start", AttrValue::Int(start))]);
    doc(schema, vec![node(schema, "ordered_list", attrs, items)])
}

/// The list's start and its items' texts, as read back from `md`.
fn read_list(schema: &Schema, md: &str) -> (Option<i64>, Vec<String>) {
    let back = doc_from_markdown_strict(schema, md).unwrap_or_else(|e| panic!("{md:?}: {e}"));
    assert_eq!(back.child_count(), 1, "{md:?} read as {back:?}");
    let list = back.child(0);
    assert_eq!(list.type_name(), "ordered_list", "{md:?}");
    let texts = list
        .content()
        .children()
        .iter()
        .map(|item| {
            let mut text = String::new();
            collect_text(item, &mut text);
            text
        })
        .collect();
    (list.attrs().get_int("start"), texts)
}

#[test]
fn a_start_near_i64_max_is_written_as_the_largest_list_number() {
    let schema = s();
    // `start + index` overflowed here: a debug build panicked on the second item.
    let d = ordered(&schema, i64::MAX, &["a", "b", "c"]);
    let md = doc_to_markdown(&d);
    assert_eq!(md, "999999999. a\n999999999. b\n999999999. c");
    assert_eq!(
        read_list(&schema, &md),
        (Some(999_999_999), vec!["a".into(), "b".into(), "c".into()])
    );
}

#[test]
fn numbers_past_nine_digits_repeat_the_largest_so_each_item_stays_an_item() {
    let schema = s();
    // `1000000000.` is not a list marker: the second item would be read as more
    // text of the first.
    let d = ordered(&schema, 999_999_998, &["a", "b", "c"]);
    let md = doc_to_markdown(&d);
    assert_eq!(md, "999999998. a\n999999999. b\n999999999. c");
    assert_eq!(
        read_list(&schema, &md),
        (Some(999_999_998), vec!["a".into(), "b".into(), "c".into()])
    );
}

#[test]
fn a_negative_start_is_written_from_zero() {
    let schema = s();
    // `-3.` is not a list marker at all: the list would read back as text.
    let d = ordered(&schema, -3, &["a", "b"]);
    let md = doc_to_markdown(&d);
    assert_eq!(md, "0. a\n1. b");
    assert_eq!(
        read_list(&schema, &md),
        (Some(0), vec!["a".into(), "b".into()])
    );
}

#[test]
fn a_start_in_range_is_numbered_exactly() {
    let schema = s();
    let d = ordered(&schema, 7, &["a", "b"]);
    assert_eq!(doc_to_markdown(&d), "7. a\n8. b");
    assert_eq!(rt(&schema, &d), "7. a\n8. b");
}
