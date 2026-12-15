//! A task item holding only a `<br>`, in a loose task list inside another
//! list's item (#3553, found by `markdown_round_trip_fuzz` at seeds 95484,
//! 79678 and 84895). pulldown-cmark consumes that item's marker with no
//! event (an HTML block follows it) and reports it again later, inside the
//! next item's paragraph. The reader gave that late event to the open item
//! containing the task list: strict refused it as a marker outside a task
//! list, and lenient read `[ ] ` back before that item's text.

use rinch_editor_core::serialize::{doc_from_markdown, doc_from_markdown_strict, doc_to_markdown};
use rinch_editor_core::{AttrValue, Attrs, Fragment, Node, Schema};

fn n(s: &Schema, name: &str, attrs: Attrs, kids: Vec<Node>) -> Node {
    s.create_node(name, attrs, Fragment::from_children(kids))
        .unwrap()
}

fn plain(s: &Schema, name: &str, kids: Vec<Node>) -> Node {
    n(s, name, Attrs::new(), kids)
}

fn p(s: &Schema, text: &str) -> Node {
    plain(s, "paragraph", vec![s.text(text).unwrap()])
}

fn br_para(s: &Schema) -> Node {
    let br = plain(s, "hard_break", vec![]);
    plain(s, "paragraph", vec![br])
}

fn task(s: &Schema, checked: bool, kids: Vec<Node>) -> Node {
    let attrs = Attrs::from_iter([("checked", AttrValue::Bool(checked))]);
    n(s, "task_item", attrs, kids)
}

/// A task list whose first item holds only a `<br>` and whose second starts
/// with a rule and is loose (a paragraph after a blank line).
fn br_tasks(s: &Schema, checked: bool) -> Node {
    let rule = plain(s, "horizontal_rule", vec![]);
    plain(
        s,
        "task_list",
        vec![
            task(s, checked, vec![br_para(s)]),
            task(s, checked, vec![rule, p(s, "b")]),
        ],
    )
}

/// `md` reads as `want` both strictly and leniently, and `want` writes as
/// something both read back as itself, and that writes again unchanged.
fn reads_as(s: &Schema, md: &str, want: &Node) {
    let strict = doc_from_markdown_strict(s, md).unwrap_or_else(|e| panic!("{md:?}: {e}"));
    assert_eq!(&strict, want, "strict read of {md:?}");
    assert_eq!(
        &doc_from_markdown(s, md).unwrap(),
        want,
        "lenient read of {md:?}"
    );
    let written = doc_to_markdown(want);
    let back = doc_from_markdown_strict(s, &written)
        .unwrap_or_else(|e| panic!("strict read of the written {written:?}: {e}"));
    assert_eq!(&back, want, "round trip through {written:?}");
    assert_eq!(doc_from_markdown(s, &written).unwrap(), back);
    assert_eq!(doc_to_markdown(&back), written, "second write");
}

#[test]
fn in_an_ordered_item_the_marker_stays_with_its_own_item() {
    let s = Schema::starter_kit();
    for (checked, mark) in [(false, " "), (true, "x")] {
        let md = format!("1. a\n\n   - [{mark}] <br>\n   - [{mark}] \n     ***\n\n     b\n");
        let item = plain(&s, "list_item", vec![p(&s, "a"), br_tasks(&s, checked)]);
        let start = Attrs::from_iter([("start", AttrValue::Int(1))]);
        let want = plain(&s, "doc", vec![n(&s, "ordered_list", start, vec![item])]);
        reads_as(&s, &md, &want);
    }
}

#[test]
fn in_a_bullet_item_and_a_task_item_too() {
    let s = Schema::starter_kit();
    let md = "- a\n\n  - [ ] <br>\n  - [ ] \n    ***\n\n    b\n";
    let item = plain(&s, "list_item", vec![p(&s, "a"), br_tasks(&s, false)]);
    let want = plain(&s, "doc", vec![plain(&s, "bullet_list", vec![item])]);
    reads_as(&s, md, &want);

    let md = "- [x] a\n\n  * [ ] <br>\n  * [ ] \n    ***\n\n    b\n";
    let outer = task(&s, true, vec![p(&s, "a"), br_tasks(&s, false)]);
    let want = plain(&s, "doc", vec![plain(&s, "task_list", vec![outer])]);
    reads_as(&s, md, &want);
}
