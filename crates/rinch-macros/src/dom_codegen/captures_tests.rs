//! The capture scan and the sibling rule ([`super`]).

use super::{collect_body_captures, collect_capture_idents, contested_names};
use quote::quote;

fn caps(src: &str) -> Vec<String> {
    let expr: syn::Expr = syn::parse_str(src).expect("parse");
    collect_capture_idents(&expr)
        .iter()
        .map(|i| i.to_string())
        .collect()
}

fn binds(src: &str) -> bool {
    let pat = syn::parse::Parser::parse_str(syn::Pat::parse_multi_with_leading_vert, src)
        .expect("parse pattern");
    super::pattern_binds_a_value(&pat)
}

#[test]
fn which_patterns_bind_a_value() {
    // Issue #2105: a pattern that binds is rebuilt on a value change.
    for src in [
        "Some(name)",
        "Some(ref name)",
        "Some(mut n)",
        "x",
        "_x",
        "(a, _)",
        "Point { x, .. }",
        "Point { x: Some(px), .. }",
        "Ok(v) | Err(v)",
        "&Some(v)",
        "[first, ..]",
        "N @ 1..=3",
    ] {
        assert!(binds(src), "{src} binds a value");
    }
    for src in [
        "None",
        "Some(_)",
        "_",
        "0",
        "1..=9",
        "Mode::Edit",
        "Mode::Edit { .. }",
        "Some(Mode::Edit)",
        // An uppercase bare identifier is read as a constant or unit
        // variant: syntax alone cannot tell `Some(N)` binding `N` from
        // matching a `const N`, and rustc's own lints treat the uppercase
        // form as the constant. Such a branch keeps the build-once
        // behaviour (documented with `#[once]`).
        "Some(N)",
        "Ok(_) | Err(_)",
        "(None, _)",
        "\"lit\"",
    ] {
        assert!(!binds(src), "{src} binds nothing");
    }
}

#[test]
fn closure_params_are_not_captures() {
    // The #32 regression repro.
    let captures = caps("(0..total_bars).filter(|b| b % 4 == 0).collect::<Vec<u32>>()");
    assert!(captures.contains(&"total_bars".to_string()));
    assert!(!captures.contains(&"b".to_string()));
}

#[test]
fn tuple_destructure_closure_params() {
    let captures = caps("data.iter().filter(|(a, b)| a > b).collect::<Vec<_>>()");
    assert!(captures.contains(&"data".to_string()));
    assert!(!captures.contains(&"a".to_string()));
    assert!(!captures.contains(&"b".to_string()));
}

#[test]
fn nested_closure_params() {
    // Outer closure's `x` shouldn't leak into the outer scan, nor should inner's `y`.
    let captures =
        caps("outer.iter().map(|x| inner.iter().map(|y| x + y).sum::<i32>()).collect::<Vec<_>>()");
    assert!(captures.contains(&"outer".to_string()));
    assert!(captures.contains(&"inner".to_string()));
    assert!(!captures.contains(&"x".to_string()));
    assert!(!captures.contains(&"y".to_string()));
}

#[test]
fn let_binding_inside_block_is_not_a_capture() {
    let captures = caps(
        "{ let extra = base.len(); items.iter().filter(|i| i.size > extra).collect::<Vec<_>>() }",
    );
    assert!(captures.contains(&"base".to_string()));
    assert!(captures.contains(&"items".to_string()));
    assert!(!captures.contains(&"extra".to_string()));
    assert!(!captures.contains(&"i".to_string()));
}

#[test]
fn rhs_of_let_sees_outer_scope() {
    // `x` in the RHS of `let x = x + 1` should refer to the outer binding,
    // which IS a capture.
    let captures = caps("{ let total = total + 1; vec![total] }");
    assert!(captures.contains(&"total".to_string()));
}

#[test]
fn pre_regression_simple_capture_still_works() {
    // The original #26 case — a non-Copy fn param used in the iter source.
    let captures = caps("variant_options(default_variant.clone())");
    assert!(captures.contains(&"default_variant".to_string()));
}

#[test]
fn if_let_binding_is_not_a_capture() {
    // The repro: `cid` is bound by `if let` inside a filter closure and used
    // in the then-branch. It must not be treated as an outer capture, while
    // the scrutinee `active_pane` still is.
    let captures = caps(
        "items.into_iter().filter(|f| if let Pane::Editor(ref cid) = active_pane.get() { f.id == *cid } else { false })",
    );
    assert!(captures.contains(&"items".to_string()));
    assert!(captures.contains(&"active_pane".to_string()));
    assert!(!captures.contains(&"cid".to_string()));
}

#[test]
fn if_let_else_branch_does_not_see_binding() {
    // A name used only in the else branch IS an outer capture; the `if let`
    // pattern binding does not leak there.
    let captures = caps("{ if let Some(x) = maybe { [x] } else { [fallback] } }");
    assert!(captures.contains(&"maybe".to_string()));
    assert!(captures.contains(&"fallback".to_string()));
    assert!(!captures.contains(&"x".to_string()));
}

#[test]
fn match_arm_binding_is_not_a_capture() {
    let captures = caps(
        "items.iter().filter(|i| match active.get() { Pane::Editor(ref c) => i.id == *c, _ => false })",
    );
    assert!(captures.contains(&"items".to_string()));
    assert!(captures.contains(&"active".to_string()));
    assert!(!captures.contains(&"c".to_string()));
}

#[test]
fn while_let_binding_is_not_a_capture() {
    let captures = caps("{ while let Some(n) = cursor.next() { total += n; } [total] }");
    assert!(captures.contains(&"cursor".to_string()));
    assert!(captures.contains(&"total".to_string()));
    assert!(!captures.contains(&"n".to_string()));
}

#[test]
fn let_chain_later_link_sees_earlier_binding() {
    // In `if let Some(x) = a && x > 0`, `x` in the second link resolves to
    // the binding from the first — not an outer capture. `a` is a capture.
    let captures = caps("{ if let Some(x) = a && x > threshold { [x] } else { [] } }");
    assert!(captures.contains(&"a".to_string()));
    assert!(captures.contains(&"threshold".to_string()));
    assert!(!captures.contains(&"x".to_string()));
}

#[test]
fn match_guard_sees_arm_binding() {
    // A `match` arm guard can reference the names bound by its pattern, so
    // those names are not outer captures — but a name used *only* in the guard
    // (`limit`) still is.
    let captures = caps(
        "items.iter().filter(|i| match active.get() { Editor(c) if c > limit => true, _ => false })",
    );
    assert!(captures.contains(&"items".to_string()));
    assert!(captures.contains(&"active".to_string()));
    assert!(captures.contains(&"limit".to_string()));
    assert!(!captures.contains(&"c".to_string()));
}

#[test]
fn nested_else_if_let_scopes_each_branch() {
    // `else if let Some(y) = b` recurses through the same `visit_expr_if`
    // path, so `y` is scoped to its own branch (not a capture) while both
    // scrutinees `a` and `b` are captured.
    let captures =
        caps("{ if let Some(x) = a { [x] } else if let Some(y) = b { [y] } else { [] } }");
    assert!(captures.contains(&"a".to_string()));
    assert!(captures.contains(&"b".to_string()));
    assert!(!captures.contains(&"x".to_string()));
    assert!(!captures.contains(&"y".to_string()));
}

/// A `for` statement binds its own loop variable. Shadow-cloning it would
/// emit `let n = n.clone();` for a name the enclosing scope doesn't have —
/// an E0425 in user code, not a fix.
#[test]
fn for_loop_pattern_is_not_a_capture() {
    let captures = caps("{ let mut sum = 0; for n in items.iter() { sum += n; } sum }");
    assert!(captures.contains(&"items".to_string()));
    assert!(!captures.contains(&"n".to_string()));
    assert!(!captures.contains(&"sum".to_string()));
}

/// An item declared inside a body captures nothing, and its parameters are
/// not names of the enclosing scope.
#[test]
fn a_nested_item_contributes_no_captures() {
    let captures = caps("{ fn double(operand: u32) -> u32 { operand * 2 } double(width) }");
    assert!(captures.contains(&"width".to_string()));
    assert!(!captures.contains(&"operand".to_string()));
}

/// Generated bodies are scanned as tokens, and every name codegen itself
/// introduces is `__`-prefixed or multi-segment, so only user values survive.
#[test]
fn generated_scaffolding_is_not_captured() {
    let body = quote! {
        let __el0 = __scope.create_element("p");
        let __child1 = rinch::core::IntoNode::into_node(row.label.clone(), __scope);
        __el0.append_child(&__child1);
        __el0
    };
    let captures: Vec<String> = collect_body_captures(&body)
        .iter()
        .map(|i| i.to_string())
        .collect();
    assert_eq!(captures, vec!["row".to_string()]);
}

/// Tokens that aren't a block expression yield nothing rather than panicking.
#[test]
fn unparseable_tokens_yield_no_captures() {
    assert!(collect_body_captures(&quote! { let x = ; }).is_empty());
}

#[test]
fn only_a_name_two_sites_share_is_contested() {
    let ids = |names: &[&str]| -> Vec<syn::Ident> {
        names
            .iter()
            .map(|n| syn::Ident::new(n, proc_macro2::Span::call_site()))
            .collect()
    };
    let cond = ids(&["row"]);
    let then = ids(&["row", "only_then"]);
    let els = ids(&["only_else"]);
    let shared = contested_names(&[&cond, &then, &els]);
    assert!(shared.contains("row"));
    assert!(!shared.contains("only_then"));
    assert!(!shared.contains("only_else"));
}

// ============================================================
// Macro arguments (issue #3574)
// ============================================================

#[test]
fn a_name_inside_a_format_macro_is_a_capture() {
    assert_eq!(caps(r#"move || format!("{:?}", chip)"#), ["chip"]);
    assert_eq!(
        caps(r#"move || format!("{chip:?} {:>w$}", 1)"#),
        ["chip", "w"]
    );
    assert_eq!(
        caps(r#"move || ::std::println!("{}", label.len())"#),
        ["label"]
    );
    assert_eq!(caps(r#"{ write!(out, "{}", n); }"#), ["out", "n"]);
    assert_eq!(caps(r#"assert_eq!(a, b, "{c}")"#), ["a", "b", "c"]);
}

#[test]
fn vec_dbg_and_a_matches_scrutinee_are_read() {
    assert_eq!(caps("vec![a, b]"), ["a", "b"]);
    assert_eq!(caps("vec![elem; count]"), ["elem", "count"]);
    assert_eq!(caps("dbg!(value)"), ["value"]);
    // The pattern and guard bind their own names.
    assert_eq!(caps("matches!(opt, Some(n) if n > limit)"), ["opt"]);
}

/// A named argument's name is not a variable, nor is the inline `{v}` that
/// refers to it; its value is read.
#[test]
fn a_named_format_argument_is_not_a_capture() {
    assert_eq!(
        caps(r#"format!("{v}{v:w$}", v = count.get(), w = width)"#),
        ["count", "width"]
    );
}

/// A field chain inside a macro captures the place, not the name: a `Copy`
/// field of a value that is not `Clone` compiles today.
#[test]
fn a_field_chain_inside_a_macro_is_not_a_capture_of_its_root() {
    assert!(caps(r#"move || format!("{}", cfg.step)"#).is_empty());
    assert!(caps(r#"format!("{}", (cfg).inner.step.to_string())"#).is_empty());
    // A method's receiver is the name itself.
    assert_eq!(caps(r#"format!("{}", cfg.get().step)"#), ["cfg"]);
    // Outside a macro the rule is unchanged.
    assert_eq!(caps("cfg.step"), ["cfg"]);
}

/// A macro that is not std's, or whose body is not its arguments, is not read.
#[test]
fn other_macros_are_not_read() {
    assert!(caps("field_of!(chip, name)").is_empty());
    assert!(caps("mine::format!(chip)").is_empty());
    assert!(caps("format!(chip as)").is_empty());
}

/// Names a macro argument binds for itself stay local to it.
#[test]
fn bindings_inside_a_macro_argument_are_not_captures() {
    assert_eq!(
        caps(r#"format!("{}", items.iter().map(|i| i + step).sum::<u32>())"#),
        ["items", "step"]
    );
}

// ============================================================
// Names that are not variables (issue #3585)
// ============================================================

/// A block's `static`, `const` and `fn` name no variable, before their
/// declaration too, and hide an outer variable of the same name.
#[test]
fn a_block_item_is_not_a_capture() {
    assert!(
        caps(
            r#"move || { static counter: AtomicU32 = AtomicU32::new(0);
                         format!("{}", counter.load(Relaxed)) }"#
        )
        .is_empty()
    );
    assert!(caps("move || { let n = limit; const limit: u32 = 3; n }").is_empty());
    // A `use` may import a module or a trait, which hides no variable.
    assert_eq!(
        caps("move || { use crate::label; label.clone() }"),
        ["label"]
    );
    assert!(caps("move || { fn helper() -> u32 { 1 } let f = helper; f() }").is_empty());
    // Only inside its block: the same name outside it is still the variable.
    assert_eq!(
        caps("move || { let a = label.len(); { static label: u8 = 0; label } }"),
        ["label"]
    );
}

/// A `macro_rules!` of a std macro's name, from its definition on, is the
/// user's macro and is not read; before it, and outside its block, std's is.
#[test]
fn a_macro_rules_of_a_known_name_is_not_read() {
    let src = r#"move || {
        let s = format!("{}", before);
        macro_rules! format { ($l:literal, $w:ident) => { stringify!($w) } }
        { format!("{}", word); }
        format!("{}", other)
    }"#;
    assert_eq!(caps(src), ["before"]);
    let src = r#"{ { macro_rules! vec { ($($w:ident),*) => { 0 } } vec![a]; } vec![b] }"#;
    assert_eq!(caps(src), ["b"]);
    // A qualified path is std's whatever the block defines.
    let src = r#"{ macro_rules! format { () => {} } std::format!("{}", c) }"#;
    assert_eq!(caps(src), ["c"]);
}

/// A body std's macro rejects is not std's macro, so it is not read.
#[test]
fn a_body_std_rejects_is_not_read() {
    // The format string must be a literal or a macro.
    assert!(caps("format!(chip, other)").is_empty());
    assert!(caps("write!(out, sep)").is_empty());
    assert!(caps("assert_eq!(a, b, message)").is_empty());
    assert!(caps("println!((\"{}\"), x)").is_empty());
    assert_eq!(caps(r#"format!(concat!("{}", "!"), x)"#), ["x"]);
    // No positional argument after a named one.
    assert!(caps(r#"format!("{a}", a = x, y)"#).is_empty());
    // `matches!` takes a pattern after the scrutinee.
    assert!(caps("matches!(v, => w)").is_empty());
    assert_eq!(caps("matches!(v, Some(_) | None,)"), ["v"]);
    // An optional format string may be missing.
    assert_eq!(caps("assert!(ok)"), ["ok"]);
    assert_eq!(caps("debug_assert_ne!(a, b)"), ["a", "b"]);
}

/// Editions 2015 and 2018 take one non-literal message in `panic!`,
/// `assert!`, `debug_assert!` and `unreachable!`; it is still read.
#[test]
fn a_bare_panic_message_is_read() {
    assert_eq!(caps("panic!(msg)"), ["msg"]);
    assert_eq!(caps("assert!(ok, msg)"), ["ok", "msg"]);
    assert_eq!(caps("unreachable!(msg)"), ["msg"]);
    // With arguments after it, it must be a format string.
    assert!(caps("panic!(msg, x)").is_empty());
    assert!(caps("format!(msg)").is_empty());
}

/// A `$fmt:expr` fragment reaches the body in an invisible group, which std
/// takes as the literal inside.
#[test]
fn a_format_string_in_an_invisible_group_is_a_literal() {
    use proc_macro2::{Delimiter, Group, TokenStream};
    let fmt = Group::new(Delimiter::None, quote! { "{}" });
    let body: TokenStream = quote! { format!(#fmt, label) };
    let expr: syn::Expr = syn::parse2(body).expect("parse");
    let names: Vec<String> = collect_capture_idents(&expr)
        .iter()
        .map(|i| i.to_string())
        .collect();
    assert_eq!(names, ["label"]);
}
