use super::*;
use syn::parse_str;

// ── Braced arm bodies: decided by the first token (issue #395) ──

/// The arm children of `match x.get() { 0 => <arm>, _ => "b" }`'s first arm,
/// as variant names.
fn first_arm(arm: &str) -> Vec<&'static str> {
    let input = format!("match x.get() {{ 0 => {arm}, _ => \"b\" }}");
    let node = match parse_str::<RsxNode>(&input) {
        Ok(node) => node,
        Err(err) => panic!("{arm} did not parse: {err}"),
    };
    let RsxNode::MatchBlock(mb) = node else {
        panic!("Expected MatchBlock");
    };
    mb.arms[0]
        .children
        .iter()
        .map(|c| match c {
            RsxNode::Text(_) => "Text",
            RsxNode::Expr(_) => "Expr",
            RsxNode::Element(_) => "Element",
            RsxNode::IfBlock(_) => "IfBlock",
            RsxNode::ForLoop(_) => "ForLoop",
            RsxNode::MatchBlock(_) => "MatchBlock",
            RsxNode::Statement(_) => "Statement",
        })
        .collect()
}

/// A braced arm holds several nodes when it starts with an element, as an
/// `if`/`for` body does. It used to take exactly one node unless the arm
/// happened to open with `let`: `unexpected token, expected }`.
#[test]
fn a_braced_arm_holds_several_elements() {
    assert_eq!(first_arm("{ div {} span {} }"), ["Element", "Element"]);
    assert_eq!(first_arm(r#"{ div { "a" } "t" }"#), ["Element", "Text"]);
    assert_eq!(first_arm("{ Card {} Badge {} }"), ["Element", "Element"]);
    // One element in braces is the unbraced arm, not an expression.
    assert_eq!(first_arm("{ div {} }"), ["Element"]);
}

/// A string literal opens rsx children too.
#[test]
fn a_braced_arm_may_start_with_text() {
    assert_eq!(first_arm(r#"{ "a" span {} }"#), ["Text", "Element"]);
    assert_eq!(first_arm(r#"{ "a" }"#), ["Text"]);
}

/// Control flow followed by more nodes is children; control flow alone is
/// still the one transparent construct #221 made it.
#[test]
fn a_braced_arm_may_start_with_control_flow() {
    assert_eq!(
        first_arm(r#"{ if c.get() { "a" } span {} }"#),
        ["IfBlock", "Element"]
    );
    assert_eq!(
        first_arm(r#"{ for i in v.get() { div {} } "tail" }"#),
        ["ForLoop", "Text"]
    );
    assert_eq!(
        first_arm(r#"{ match y.get() { 0 => "z", _ => "n" } div {} }"#),
        ["MatchBlock", "Element"]
    );
    assert_eq!(
        first_arm(r#"{ match y.get() { 0 => "z", _ => "n" } }"#),
        ["MatchBlock"]
    );
}

/// `let` keeps opening children (issue #102 Gap 2), now with several nodes.
#[test]
fn a_braced_let_arm_holds_several_nodes() {
    assert_eq!(
        first_arm("{ let k = 1; div {} span {} }"),
        ["Statement", "Element", "Element"]
    );
}

/// Everything else in a braced arm is the expression it always was. The
/// call arm is `examples/ui-zoo/src/lib.rs`'s section routing; `{a.clone()}`
/// is `rsx_captured_handle_branch.rs`'s; the issue's own suggestion (always
/// children) broke both.
#[test]
fn a_braced_arm_expression_stays_an_expression() {
    assert_eq!(first_arm("{ overview_section(__scope) }"), ["Expr"]);
    assert_eq!(first_arm("{a.clone()}"), ["Expr"]);
    assert_eq!(first_arm("{|| count.get()}"), ["Expr"]);
    assert_eq!(first_arm("{ move || count.get() }"), ["Expr"]);
    assert_eq!(first_arm("{ panel }"), ["Expr"]);
    assert_eq!(
        first_arm("{ items.iter().map(f).collect::<Vec<_>>() }"),
        ["Expr"]
    );
    assert_eq!(first_arm("{ rinch::helper(__scope) }"), ["Expr"]);
}

/// `{ Name { … } }` reads as a component, as `Name { … }` unbraced does —
/// the first token decides, so a Rust struct literal in a braced arm is no
/// longer one. A *path* (`a::Point { … }`) is not an element name, so it
/// stays an expression.
#[test]
fn a_braced_struct_literal_shape_is_a_component() {
    assert_eq!(first_arm("{ Point { x: 1, y: 2 } }"), ["Element"]);
    assert_eq!(first_arm("{ geom::Point { x: 1, y: 2 } }"), ["Expr"]);
}

/// #221's diagnostic still fires for a braced arm of non-rsx control flow.
#[test]
fn a_braced_arm_of_non_rsx_control_flow_is_still_rejected() {
    let input = "match x.get() { 0 => { if c.get() { helper() } else { other() } }, _ => \"b\" }";
    let msg = match parse_str::<RsxNode>(input) {
        Err(err) => err.to_string(),
        Ok(_) => panic!("braced control flow with non-rsx bodies must not compile"),
    };
    assert!(msg.contains("renders once and never updates"), "{msg}");
}

/// The error a braced arm reports, as text.
fn arm_error(arm: &str) -> String {
    let input = format!("match x.get() {{ 0 => {arm}, _ => \"b\" }}");
    match parse_str::<RsxNode>(&input) {
        Err(err) => err.to_string(),
        Ok(_) => panic!("{arm} must not parse"),
    }
}

/// A typo in a multi-node arm led by control flow is reported at the typo
/// (`class "x"` is an element named `class` missing its braces), not as a
/// struct-literal error inside the valid `if` body, and not as #221's
/// "renders once" — the author wrote no braced control flow (PR #1017
/// review, F1).
#[test]
fn a_typo_after_leading_control_flow_is_reported_at_the_typo() {
    let msg = arm_error(r#"{ if c.get() { b { "a" } } span { "b" } i { class "x" } }"#);
    assert_eq!(msg, "expected curly braces");
    let msg =
        arm_error(r#"{ for i in v.get() { b { {i.to_string()} } } span { "b" } i { class "x" } }"#);
    assert_eq!(msg, "expected curly braces");
    let msg = arm_error(r#"{ if c.get() { "a" } span { "b" "c" d } }"#);
    assert!(!msg.contains("renders once"), "{msg}");
    // `d` is the last token of `span { … }`, so the element runs out of input.
    assert_eq!(msg, "unexpected end of input, expected curly braces");
    // An element-led arm whose own head is the typo reports it there too,
    // not as a struct-literal error from the expression path.
    let msg = arm_error(r#"{ i { class "x" } span { "b" } }"#);
    assert_eq!(msg, "expected curly braces");
}

/// A typo *inside* a leading control-flow head, a non-rsx body in it, or a
/// following element missing its braces is reported by the rsx parser, not
/// as a struct-literal error at a valid token or as #221's "renders once"
/// (PR #1017 review round 2, R1).
#[test]
fn a_typo_in_or_right_after_a_leading_control_flow_head_is_rsx_reported() {
    let msg = arm_error(r#"{ if c.get() { b { "a" } i { class "x" } } span { "s" } }"#);
    assert_eq!(msg, "expected curly braces");
    let msg = arm_error(r#"{ match y.get() { 0 => "a", _ => helper() } span { "s" } }"#);
    assert!(!msg.contains("renders once"), "{msg}");
    assert_eq!(msg, "expected curly braces");
    let msg = arm_error(r#"{ if c.get() { "a" } span }"#);
    assert!(!msg.contains("renders once"), "{msg}");
    assert_eq!(msg, "unexpected end of input, expected curly braces");
    // Past an `else if … else` chain to the node that follows it.
    let msg = arm_error(
        r#"{ if c.get() { b { class "x" } } else if d.get() { "d" } else { "n" } span {} }"#,
    );
    assert_eq!(msg, "expected curly braces");
    // A lone braced control flow of non-rsx bodies is still #221's case.
    let msg = arm_error("{ match y.get() { 0 => helper(), _ => other() } }");
    assert!(msg.contains("renders once"), "{msg}");
}

/// A struct literal that is not an rsx element — shorthand fields, a `..`
/// base — is still the expression it was on main (review round 2, R2).
#[test]
fn a_struct_literal_that_is_not_rsx_stays_an_expression() {
    assert_eq!(first_arm("{ Foo { a } }"), ["Expr"]);
    assert_eq!(first_arm("{ Foo { ..Default::default() } }"), ["Expr"]);
    assert_eq!(
        first_arm("{ Foo { a: 1, ..Default::default() }.into_node(__scope) }"),
        ["Expr"]
    );
    // A typo'd element is no complete expression, so it is still rsx's error.
    assert_eq!(
        arm_error(r#"{ i { class "x" } span {} }"#),
        "expected curly braces"
    );
}

/// `let` and `,` after the first node continue the children (review round
/// 2, R3).
#[test]
fn let_and_comma_after_the_first_node_continue_the_children() {
    assert_eq!(
        first_arm(r#"{ if c.get() { "a" } let k = 1; span {} }"#),
        ["IfBlock", "Statement", "Element"]
    );
    assert_eq!(first_arm(r#"{ "a", "b" }"#), ["Text", "Text"]);
}

/// Control flow followed by something that starts no rsx node (a method
/// call, an operator) is the one Rust expression it always was, not a
/// children parse that fails at the `.` (PR #1017 review, F2).
#[test]
fn control_flow_followed_by_a_method_call_stays_an_expression() {
    assert_eq!(
        first_arm(r#"{ if a { "b" } else { "c" } .len() }"#),
        ["Expr"]
    );
    assert_eq!(
        first_arm(r#"{ if c.get() { "a" } else { "b" } == d }"#),
        ["Expr"]
    );
}

/// A literal or `Name { … }` with a method called on it is an expression,
/// as before #395 (PR #1017 review, F3).
#[test]
fn a_method_on_a_leading_literal_or_struct_stays_an_expression() {
    assert_eq!(first_arm(r#"{ "a".to_string() }"#), ["Expr"]);
    assert_eq!(first_arm(r#"{ "a".into() }"#), ["Expr"]);
    assert_eq!(first_arm("{ Foo { a: 1 }.into_node(__scope) }"), ["Expr"]);
}

/// An arm may lead with an interpolation when more nodes follow; a lone
/// braced expression keeps its old meaning, including a braced `match` of
/// non-rsx arms, which is a plain Rust block there, not #221's error
/// (PR #1017 review, F4).
#[test]
fn a_braced_arm_may_start_with_an_interpolation() {
    assert_eq!(first_arm("{ {label} span {} }"), ["Expr", "Element"]);
    assert_eq!(first_arm(r#"{ {|| x.get()} " items" }"#), ["Expr", "Text"]);
    assert_eq!(first_arm("{ {x} }"), ["Expr"]);
    // A braced head after control flow is another node.
    assert_eq!(
        first_arm(r#"{ if c.get() { "a" } { helper() } }"#),
        ["IfBlock", "Expr"]
    );
    // A double brace around rsx control flow keeps its pre-#395 meaning,
    // a plain Rust block: only a head followed by more nodes is children.
    assert_eq!(
        first_arm(r#"{ { match y.get() { 0 => "z", _ => "n" } } }"#),
        ["Expr"]
    );
    assert_eq!(
        first_arm("{ { match y.get() { 0 => helper(), _ => other() } } }"),
        ["Expr"]
    );
}
