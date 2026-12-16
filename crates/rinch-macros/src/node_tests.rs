use super::*;
use syn::parse_str;

/// Helper to check what variant was parsed.
fn parse_variant(input: &str) -> &'static str {
    match parse_str::<RsxNode>(input) {
        Ok(RsxNode::Text(_)) => "Text",
        Ok(RsxNode::Expr(_)) => "Expr",
        Ok(RsxNode::Element(_)) => "Element",
        Ok(RsxNode::IfBlock(_)) => "IfBlock",
        Ok(RsxNode::ForLoop(_)) => "ForLoop",
        Ok(RsxNode::MatchBlock(_)) => "MatchBlock",
        Ok(RsxNode::Statement(_)) => "Statement",
        Err(_) => "Error",
    }
}

// ── Text literal parsing ─────────────────────────────────────

#[test]
fn parse_text_literal() {
    assert_eq!(parse_variant(r#""hello world""#), "Text");
}

#[test]
fn parse_text_empty_string() {
    assert_eq!(parse_variant(r#""""#), "Text");
}

#[test]
fn parse_text_with_special_chars() {
    assert_eq!(parse_variant(r#""hello <b>world</b>""#), "Text");
}

// ── Braced expression parsing ────────────────────────────────

#[test]
fn parse_braced_expression_integer() {
    assert_eq!(parse_variant("{ 42 }"), "Expr");
}

#[test]
fn parse_braced_expression_variable() {
    assert_eq!(parse_variant("{ x }"), "Expr");
}

#[test]
fn parse_braced_expression_method_call() {
    assert_eq!(parse_variant("{ count.get() }"), "Expr");
}

#[test]
fn parse_braced_expression_to_string() {
    assert_eq!(parse_variant("{ count.get().to_string() }"), "Expr");
}

#[test]
fn parse_braced_expression_format() {
    assert_eq!(parse_variant(r#"{ format!("val: {}", x) }"#), "Expr");
}

// ── Braced closure parsing ───────────────────────────────────

#[test]
fn parse_braced_closure() {
    assert_eq!(parse_variant("{|| count.get()}"), "Expr");
}

#[test]
fn parse_braced_closure_with_to_string() {
    assert_eq!(parse_variant("{|| count.get().to_string()}"), "Expr");
}

#[test]
fn parse_braced_closure_with_if() {
    assert_eq!(
        parse_variant(r#"{|| if count.get() > 5 { "high" } else { "low" }}"#),
        "Expr"
    );
}

#[test]
fn parse_braced_move_closure() {
    assert_eq!(parse_variant("{move || count.get()}"), "Expr");
}

// ── Bare closure parsing (For view functions) ────────────────

#[test]
fn parse_bare_closure_simple() {
    assert_eq!(parse_variant("|item| { item }"), "Expr");
}

#[test]
fn parse_bare_closure_with_body() {
    assert_eq!(parse_variant("|item| { item.name.clone() }"), "Expr");
}

#[test]
fn parse_bare_closure_with_type_annotation() {
    assert_eq!(
        parse_variant("|item: &ForItem| { item.name.clone() }"),
        "Expr"
    );
}

#[test]
fn parse_move_closure() {
    assert_eq!(parse_variant("move |x| x + 1"), "Expr");
}

#[test]
fn parse_move_closure_with_block() {
    assert_eq!(parse_variant("move |x| { x + 1 }"), "Expr");
}

// ── Element parsing ──────────────────────────────────────────

#[test]
fn parse_element_simple() {
    assert_eq!(parse_variant("div {}"), "Element");
}

#[test]
fn parse_element_with_text() {
    assert_eq!(parse_variant(r#"div { "hello" }"#), "Element");
}

#[test]
fn parse_element_with_props() {
    assert_eq!(parse_variant(r#"div { class: "foo" }"#), "Element");
}

#[test]
fn parse_element_nested() {
    assert_eq!(parse_variant(r#"div { p { "hello" } }"#), "Element");
}

// ── Component parsing (PascalCase → Element) ──────────

#[test]
fn parse_component() {
    assert_eq!(parse_variant(r#"Button { variant: "filled" }"#), "Element");
}

#[test]
fn parse_show_component() {
    assert_eq!(parse_variant("Show { when: {|| true} }"), "Element");
}

#[test]
fn parse_for_component() {
    assert_eq!(
        parse_variant("For { each: {|| vec![]}, |item| { item } }"),
        "Element"
    );
}

// ── If block parsing ─────────────────────────────────────────

#[test]
fn parse_if_simple() {
    assert_eq!(parse_variant(r#"if visible { p { "yes" } }"#), "IfBlock");
}

#[test]
fn parse_if_method_call_condition() {
    assert_eq!(
        parse_variant(r#"if visible.get() { p { "yes" } }"#),
        "IfBlock"
    );
}

#[test]
fn parse_if_else() {
    assert_eq!(
        parse_variant(r#"if visible.get() { p { "yes" } } else { p { "no" } }"#),
        "IfBlock"
    );
}

#[test]
fn parse_if_else_if_else() {
    let input = r#"if a.get() { p { "a" } } else if b.get() { p { "b" } } else { p { "c" } }"#;
    let node = parse_str::<RsxNode>(input).unwrap();
    match node {
        RsxNode::IfBlock(if_block) => {
            assert!(!if_block.is_if_let);
            assert!(if_block.else_branch.is_some());
            match if_block.else_branch.as_ref().unwrap() {
                RsxElseBranch::ElseIf(inner) => {
                    assert!(inner.else_branch.is_some());
                    assert!(matches!(
                        inner.else_branch.as_ref().unwrap(),
                        RsxElseBranch::Else(_)
                    ));
                }
                _ => panic!("Expected ElseIf"),
            }
        }
        _ => panic!("Expected IfBlock"),
    }
}

#[test]
fn parse_if_let() {
    let input = r#"if let Some(x) = value.get() { p { "found" } }"#;
    let node = parse_str::<RsxNode>(input).unwrap();
    match node {
        RsxNode::IfBlock(if_block) => {
            assert!(if_block.is_if_let);
            assert!(if_block.pattern.is_some());
            assert!(if_block.else_branch.is_none());
        }
        _ => panic!("Expected IfBlock"),
    }
}

#[test]
fn parse_if_comparison() {
    assert_eq!(
        parse_variant(r#"if count.get() > 5 { p { "big" } }"#),
        "IfBlock"
    );
}

// ── For loop parsing ─────────────────────────────────────────

#[test]
fn parse_for_simple() {
    assert_eq!(
        parse_variant(r#"for item in items.get() { div { "item" } }"#),
        "ForLoop"
    );
}

#[test]
fn parse_for_tuple_pattern() {
    assert_eq!(
        parse_variant(r#"for (i, item) in items.get().into_iter().enumerate() { div { "item" } }"#),
        "ForLoop"
    );
}

#[test]
fn parse_for_with_children() {
    let input = r#"for todo in todos.get() { div { key: todo.id, "text" } }"#;
    let node = parse_str::<RsxNode>(input).unwrap();
    match node {
        RsxNode::ForLoop(for_loop) => {
            assert_eq!(for_loop.children.len(), 1);
        }
        _ => panic!("Expected ForLoop"),
    }
}

// ── Match block parsing ──────────────────────────────────────

#[test]
fn parse_match_simple() {
    let input =
        r#"match tab.get() { 0 => div { "Home" }, 1 => div { "About" }, _ => div { "404" } }"#;
    assert_eq!(parse_variant(input), "MatchBlock");
}

#[test]
fn parse_match_arms() {
    let input =
        r#"match tab.get() { 0 => div { "Home" }, 1 => div { "About" }, _ => div { "404" } }"#;
    let node = parse_str::<RsxNode>(input).unwrap();
    match node {
        RsxNode::MatchBlock(match_block) => {
            assert_eq!(match_block.arms.len(), 3);
        }
        _ => panic!("Expected MatchBlock"),
    }
}

#[test]
fn parse_match_with_guard() {
    let input = r#"match x.get() { n if n > 5 => div { "big" }, _ => div { "small" } }"#;
    let node = parse_str::<RsxNode>(input).unwrap();
    match node {
        RsxNode::MatchBlock(match_block) => {
            assert_eq!(match_block.arms.len(), 2);
            assert!(match_block.arms[0].guard.is_some());
            assert!(match_block.arms[1].guard.is_none());
        }
        _ => panic!("Expected MatchBlock"),
    }
}

#[test]
fn parse_match_with_text_arm() {
    let input = r#"match x.get() { 0 => "hello", _ => "world" }"#;
    let node = parse_str::<RsxNode>(input).unwrap();
    match node {
        RsxNode::MatchBlock(match_block) => {
            assert_eq!(match_block.arms.len(), 2);
            assert!(matches!(&match_block.arms[0].children[0], RsxNode::Text(_)));
        }
        _ => panic!("Expected MatchBlock"),
    }
}

#[test]
fn parse_match_arm_with_let_block() {
    // A braced arm body starting with `let` parses as statements + node,
    // like an if/for body (issue #102 Gap 2).
    let input = r#"match x.get() { 0 => { let k = 1; div { "a" } }, _ => "b" }"#;
    let node = parse_str::<RsxNode>(input).unwrap();
    match node {
        RsxNode::MatchBlock(mb) => {
            assert_eq!(mb.arms.len(), 2);
            assert_eq!(mb.arms[0].children.len(), 2);
            assert!(matches!(&mb.arms[0].children[0], RsxNode::Statement(_)));
            assert!(matches!(&mb.arms[0].children[1], RsxNode::Element(_)));
            // The non-block arm is unchanged (single node).
            assert_eq!(mb.arms[1].children.len(), 1);
            assert!(matches!(&mb.arms[1].children[0], RsxNode::Text(_)));
        }
        _ => panic!("Expected MatchBlock"),
    }
}

#[test]
fn parse_match_arm_braced_expr_stays_single_node() {
    // A braced arm body that is NOT a `let` block keeps single-node behavior
    // (reactive embed) — no regression from the Gap 2 change.
    let input = r#"match x.get() { 0 => {|| count.get()}, _ => div {} }"#;
    let node = parse_str::<RsxNode>(input).unwrap();
    match node {
        RsxNode::MatchBlock(mb) => {
            assert_eq!(mb.arms[0].children.len(), 1);
            assert!(matches!(&mb.arms[0].children[0], RsxNode::Expr(_)));
        }
        _ => panic!("Expected MatchBlock"),
    }
}

// ── Braced control flow (issue #221) ─────────────────────────

/// A brace around control flow is transparent: the same reactive node the
/// unbraced form produces. It used to parse as a plain `Expr`, which
/// codegens through `IntoNode::into_node` and renders exactly once.
#[test]
fn braced_control_flow_parses_as_control_flow() {
    assert_eq!(
        parse_variant(r#"{ match x.get() { 0 => div { "a" }, _ => div { "b" } } }"#),
        "MatchBlock"
    );
    assert_eq!(
        parse_variant(r#"{ if flag.get() { div { "a" } } else { div { "b" } } }"#),
        "IfBlock"
    );
    // No `else` — still control flow.
    assert_eq!(parse_variant(r#"{ if flag.get() { "a" } }"#), "IfBlock");
    assert_eq!(
        parse_variant(r#"{ for item in items.get() { div { "row" } } }"#),
        "ForLoop"
    );
    // `if let`, which parses through the same RsxIfBlock path.
    assert_eq!(
        parse_variant(r#"{ if let Some(n) = slot.get() { div { {n} } } }"#),
        "IfBlock"
    );
}

/// Braced control flow nested in a `match` arm — the shape issue #221
/// reports, and the reason it was found in the arm position: `_ => { … }`
/// is where a brace is most idiomatic.
#[test]
fn a_braced_arm_body_of_control_flow_parses_as_control_flow() {
    let input = r#"match outer.get() { 0 => div { "none" }, _ => { match inner.get() { 0 => "zero", _ => "many" } } }"#;
    let node = parse_str::<RsxNode>(input).unwrap();
    match node {
        RsxNode::MatchBlock(mb) => {
            assert_eq!(mb.arms[1].children.len(), 1);
            assert!(matches!(&mb.arms[1].children[0], RsxNode::MatchBlock(_)));
        }
        _ => panic!("Expected MatchBlock"),
    }
}

/// Everything else in braces is the expression it has always been — these
/// never start with a control-flow keyword, so they never reach the trial
/// parse. The middle one is this repo's own idiom
/// (`examples/ui-zoo/src/lib.rs`).
#[test]
fn a_braced_expression_is_still_an_expression() {
    assert_eq!(parse_variant("{ count.to_string() }"), "Expr");
    assert_eq!(parse_variant("{ overview_section(__scope) }"), "Expr");
    assert_eq!(parse_variant("{|| count.get()}"), "Expr");
    assert_eq!(
        parse_variant("{ items.iter().map(render).collect() }"),
        "Expr"
    );
}

/// Control flow whose bodies are Rust expressions rather than rsx cannot be
/// made reactive by dropping the brace, so it is rejected instead of
/// rendering once in silence. The message has to carry both ways out,
/// because the right one depends on what the author meant.
#[test]
fn braced_control_flow_that_is_not_rsx_is_rejected() {
    let msg = match parse_str::<RsxNode>("{ if c.get() { helper() } else { other() } }") {
        Err(err) => err.to_string(),
        Ok(_) => panic!("braced control flow with non-rsx bodies must not compile"),
    };
    assert!(msg.contains("renders once and never updates"), "{msg}");
    assert!(msg.contains("drop the braces"), "{msg}");
    assert!(msg.contains("closure"), "{msg}");

    // The exact shape issue #221 reports: arms written as nested `rsx!`.
    let msg = match parse_str::<RsxNode>(
        r#"{ match sel.get() { Some(p) => rsx! { div { "a" } }, None => rsx! { div { "b" } } } }"#,
    ) {
        Err(err) => err.to_string(),
        Ok(_) => panic!("nested rsx! arms cannot be parsed as rsx nodes"),
    };
    assert!(msg.contains("renders once and never updates"), "{msg}");
}

// ── Error cases ──────────────────────────────────────────────

#[test]
fn parse_fails_on_empty_input() {
    assert!(parse_str::<RsxNode>("").is_err());
}

#[test]
fn parse_fails_on_invalid_token() {
    // A lone number without braces is not valid RSX
    assert_eq!(parse_variant("42"), "Error");
}
