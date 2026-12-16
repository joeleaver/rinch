//! Generated content kept in step incrementally (#3671): a list marker that
//! arrives and leaves, and a generated box whose text changes in place.

use accesskit::Role;

use rinch_core::dom::DomTree;

use crate::support::Harness;

fn markers(h: &Harness) -> usize {
    h.with_role(Role::ListMarker).len()
}

#[test]
fn a_list_marker_arriving_and_leaving_is_sent() {
    let mut h = Harness::new(
        r#"<style>.bare { list-style: none }</style>
           <ul><li id="l" class="bare">one</li></ul>"#,
    );
    assert_eq!(markers(&h), 0);
    h.set_attr("#l", "class", "");
    h.sync();
    assert_eq!(markers(&h), 1);
    h.set_attr("#l", "class", "bare");
    h.sync();
    assert_eq!(markers(&h), 0);
}

#[test]
fn a_kept_generated_box_whose_content_changes_renames_its_owner() {
    let mut h = Harness::new(
        r#"<style>.a::before { content: "One "; } .b::before { content: "Two "; }</style>
           <button id="b" class="a" style="width:100px;height:30px">Go</button>"#,
    );
    assert_eq!(h.node("#b").label().as_deref(), Some("One Go"));
    h.set_attr("#b", "class", "b");
    h.sync();
    assert_eq!(h.node("#b").label().as_deref(), Some("Two Go"));
}

#[test]
fn attr_content_follows_its_attribute() {
    let mut h = Harness::new(
        r#"<style>button::before { content: attr(data-n) " "; }</style>
           <button id="b" data-n="3" style="width:100px;height:30px">items</button>"#,
    );
    assert_eq!(h.node("#b").label().as_deref(), Some("3 items"));
    h.set_attr("#b", "data-n", "4");
    h.sync();
    assert_eq!(h.node("#b").label().as_deref(), Some("4 items"));
}

#[test]
fn counter_content_follows_the_count() {
    let mut h = Harness::new(
        r#"<style>li::before { content: counter(list-item) ". "; }</style>
           <ol id="o"><li id="first" style="list-style:none">a</li><li id="second" style="list-style:none">b</li></ol>"#,
    );
    let text = |h: &Harness| -> Vec<String> {
        h.with_role(Role::Label)
            .iter()
            .filter_map(|l| l.value().map(|v| v.to_string()))
            .collect()
    };
    assert!(text(&h).contains(&"2.".to_string()), "{:?}", text(&h));
    // Removing the first item renumbers the second in place.
    let first = h.dom("#first");
    let o = h.dom("#o");
    h.doc.remove_child(o, first);
    h.sync();
    let t = text(&h);
    assert!(
        t.contains(&"1.".to_string()) && !t.contains(&"2.".to_string()),
        "{t:?}"
    );
}
