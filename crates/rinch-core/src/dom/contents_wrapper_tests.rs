//! A transparent wrapper suits the namespace it lands in (#3274).

use super::*;
use crate::IntoNode;
use crate::dom::mock::MockDomDocument;
use crate::dom::{DomTree, NodeHandle, RenderScope};
use std::cell::RefCell;
use std::rc::Rc;

type Doc = Rc<RefCell<MockDomDocument>>;

fn doc() -> Doc {
    Rc::new(RefCell::new(MockDomDocument::new()))
}

/// A root scope over `<body>`, the way an app's root render runs.
fn root_scope(doc: &Doc) -> RenderScope {
    let body = doc.borrow().body();
    RenderScope::new(doc.clone(), body)
}

/// A scope whose parent is `parent`, the way `if`/`for`/`match` build a branch.
fn branch_scope(doc: &Doc, parent: &NodeHandle) -> RenderScope {
    RenderScope::new(doc.clone(), parent.node_id())
}

/// `body > svg`, and the scope that built it.
fn svg_in_body(doc: &Doc) -> (RenderScope, NodeHandle) {
    let mut scope = root_scope(doc);
    let svg = scope.create_element("svg");
    scope.parent().append_child(&svg);
    (scope, svg)
}

fn is_html_wrapper(node: &NodeHandle) -> bool {
    node.tag_name().as_deref() == Some("div")
        && node.get_attribute("style").as_deref() == Some("display:contents")
}

#[test]
fn svg_elements_hold_svg_content_and_foreign_object_holds_html() {
    let doc = doc();
    let (mut scope, svg) = svg_in_body(&doc);
    let g = scope.create_element("g");
    svg.append_child(&g);
    let fo = scope.create_element("foreignObject");
    svg.append_child(&fo);
    let div = scope.create_element("div");
    fo.append_child(&div);

    assert!(is_svg_content(&svg));
    assert!(is_svg_content(&g));
    assert!(!is_svg_content(&fo), "foreignObject's children are HTML");
    assert!(!is_svg_content(&div));
    assert!(!is_svg_content(&scope.parent()), "<body>");
}

/// `a`, `script`, `style` and `title` name both an HTML and an SVG element:
/// their parent settles it.
#[test]
fn an_ambiguous_tag_is_settled_by_its_parent() {
    let doc = doc();
    let (mut scope, svg) = svg_in_body(&doc);
    let svg_a = scope.create_element("a");
    svg.append_child(&svg_a);
    let html_a = scope.create_element("a");
    scope.parent().append_child(&html_a);
    let detached_a = scope.create_element("a");

    assert!(is_svg_content(&svg_a));
    assert!(!is_svg_content(&html_a));
    assert!(!is_svg_content(&detached_a));
}

#[test]
fn a_branch_under_svg_is_wrapped_in_a_g_and_one_under_html_in_a_contents_div() {
    let doc = doc();
    let (mut scope, svg) = svg_in_body(&doc);
    let div = scope.create_element("div");
    scope.parent().append_child(&div);

    let in_svg = create_contents_wrapper(&mut branch_scope(&doc, &svg));
    assert_eq!(in_svg.tag_name().as_deref(), Some("g"));
    assert_eq!(in_svg.get_attribute("style"), None, "a bare <g>");

    let in_div = create_contents_wrapper(&mut branch_scope(&doc, &div));
    assert!(is_html_wrapper(&in_div));
}

/// A component or an expression built for an `<svg>` runs in its caller's
/// scope, whose own parent is `<body>`: the declared destination decides.
#[test]
fn a_declared_destination_overrides_the_scopes_parent_while_it_lives() {
    let doc = doc();
    let (mut scope, svg) = svg_in_body(&doc);

    assert!(is_html_wrapper(&create_contents_wrapper(&mut scope)));
    {
        let _dest = build_into(&scope, &svg);
        let w = create_contents_wrapper(&mut scope);
        assert_eq!(w.tag_name().as_deref(), Some("g"));
    }
    assert!(
        is_html_wrapper(&create_contents_wrapper(&mut scope)),
        "the guard's drop ends the declaration"
    );
}

/// A destination is the declaring scope's alone: a branch built meanwhile
/// (the initial run of an `if` inside the component) has its own parent.
#[test]
fn a_destination_does_not_reach_another_scope() {
    let doc = doc();
    let (mut scope, svg) = svg_in_body(&doc);
    let fo = scope.create_element("foreignObject");
    svg.append_child(&fo);

    let _dest = build_into(&scope, &svg);
    let w = create_contents_wrapper(&mut branch_scope(&doc, &fo));
    assert!(is_html_wrapper(&w), "the branch lands in foreignObject");
}

#[test]
fn nested_destinations_of_one_scope_take_the_innermost() {
    let doc = doc();
    let (mut scope, svg) = svg_in_body(&doc);
    let fo = scope.create_element("foreignObject");
    svg.append_child(&fo);

    let _outer = build_into(&scope, &svg);
    {
        let _inner = build_into(&scope, &fo);
        assert!(is_html_wrapper(&create_contents_wrapper(&mut scope)));
    }
    let w = create_contents_wrapper(&mut scope);
    assert_eq!(w.tag_name().as_deref(), Some("g"));
}

/// Guards dropped out of order, or an inner one forgotten, leave no entry
/// behind: after the outer guard goes, the scope's own parent decides again.
#[test]
fn an_out_of_order_or_forgotten_guard_leaves_no_destination_behind() {
    let doc = doc();
    let (mut scope, svg) = svg_in_body(&doc);

    let outer = build_into(&scope, &svg);
    let inner = build_into(&scope, &svg);
    drop(outer);
    drop(inner);
    assert!(is_html_wrapper(&create_contents_wrapper(&mut scope)));

    let outer = build_into(&scope, &svg);
    std::mem::forget(build_into(&scope, &svg));
    drop(outer);
    assert!(is_html_wrapper(&create_contents_wrapper(&mut scope)));
}

/// As an element's child a list of nodes takes no wrapper at all; where it
/// must be one node, its wrapper suits where it lands.
#[test]
fn a_vec_of_nodes_appends_bare_or_wraps_for_its_namespace() {
    let doc = doc();
    let (mut scope, svg) = svg_in_body(&doc);
    let shapes = |s: &mut RenderScope| vec![s.create_element("rect"), s.create_element("line")];

    let list = shapes(&mut scope);
    list.append_into(&mut scope, &svg);
    let tags: Vec<_> = svg.children().iter().map(|c| c.tag_name()).collect();
    assert_eq!(tags, [Some("rect".into()), Some("line".into())]);

    Some(scope.create_element("circle")).append_into(&mut scope, &svg);
    None::<NodeHandle>.append_into(&mut scope, &svg);
    assert_eq!(svg.children().len(), 3);

    let mut branch = branch_scope(&doc, &svg);
    let list = shapes(&mut branch);
    let wrapped = list.into_node(&mut branch);
    assert_eq!(wrapped.tag_name().as_deref(), Some("g"));
    assert_eq!(wrapped.children().len(), 2);
}
