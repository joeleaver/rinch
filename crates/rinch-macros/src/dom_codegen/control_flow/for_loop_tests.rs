//! How much work generating nested `for` views takes (issue #3577).

use super::generate_for_loop;
use crate::dom_codegen::DomCodegenContext;
use crate::node::RsxForLoop;

/// `depth` nested `for`s, each with two sites that name one field of its
/// item, so each view needs #3127's clone plan.
fn nested(depth: usize) -> String {
    let mut src = String::from("span {}");
    for level in (0..depth).rev() {
        src = format!(
            r#"for c{level} in rows{level}.get() {{
                div {{
                    key: c{level}.id,
                    title: format!("{{}}", c{level}.name),
                    button {{ onclick: move || announce.set(c{level}.name.clone()) }}
                    {src}
                }}
            }}"#
        );
    }
    src
}

/// The identifiers generating `depth` nested views drew from the context: one
/// per element, closure and view each time one is generated, so it counts
/// how many times each node was generated.
fn work(depth: usize) -> usize {
    let block: RsxForLoop = syn::parse_str(&nested(depth)).expect("parses");
    let parent = syn::Ident::new("__parent", proc_macro2::Span::call_site());
    let mut ctx = DomCodegenContext::new();
    generate_for_loop(&block, &parent, &mut ctx);
    ctx.var_counter
}

/// Each view is generated at most twice (once to record its sites, once with
/// the plan) and a nested view's body is not generated again by the second
/// pass of the view around it, so each level adds the same work. Before the
/// fix each level doubled the work of the levels inside it.
#[test]
fn each_nested_level_adds_the_same_work() {
    let work: Vec<usize> = (1..=8).map(work).collect();
    let steps: Vec<usize> = work.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(
        steps.iter().all(|step| *step == steps[0]),
        "work by depth {work:?}"
    );
}
