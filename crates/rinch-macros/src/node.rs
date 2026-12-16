//! RSX node types.

use proc_macro2::TokenTree;
use syn::parse::{Parse, ParseStream};
use syn::{Expr, LitStr, Pat, Result, Token, token};

use crate::element::RsxElement;

/// A node in the RSX tree.
pub enum RsxNode {
    /// A component or HTML element with optional props and children.
    Element(RsxElement),
    /// A text literal.
    Text(LitStr),
    /// A Rust expression in braces.
    Expr(Expr),
    /// An `if` / `else if` / `else` block.
    IfBlock(RsxIfBlock),
    /// A `for ... in ...` loop.
    ForLoop(RsxForLoop),
    /// A `match` block.
    MatchBlock(RsxMatchBlock),
    /// A `let` statement (allowed inside control flow bodies).
    Statement(syn::Stmt),
}

impl Parse for RsxNode {
    fn parse(input: ParseStream) -> Result<Self> {
        if input.peek(LitStr) {
            Ok(RsxNode::Text(input.parse()?))
        } else if input.peek(token::Brace) {
            parse_braced_node(input)
        } else if input.peek(Token![|]) || input.peek(Token![move]) {
            // Parse bare closure as expression (for For component view functions)
            Ok(RsxNode::Expr(input.parse()?))
        } else if input.peek(Token![#]) {
            parse_marked_control_flow(input)
        } else if input.peek(Token![if]) {
            Ok(RsxNode::IfBlock(input.parse()?))
        } else if input.peek(Token![for]) {
            Ok(RsxNode::ForLoop(input.parse()?))
        } else if input.peek(Token![match]) {
            Ok(RsxNode::MatchBlock(input.parse()?))
        } else {
            Ok(RsxNode::Element(input.parse()?))
        }
    }
}

/// `#[once] if …` / `#[once] match …` in node position (issue #2105).
///
/// The attribute is parsed by the `if`/`match` itself; this only checks that
/// one of them follows, so `#[once] div { … }` is an error at the attribute
/// rather than a confusing one further on.
fn parse_marked_control_flow(input: ParseStream) -> Result<RsxNode> {
    let ahead = input.fork();
    ahead.call(syn::Attribute::parse_outer)?;
    if ahead.peek(Token![if]) {
        Ok(RsxNode::IfBlock(input.parse()?))
    } else if ahead.peek(Token![match]) {
        Ok(RsxNode::MatchBlock(input.parse()?))
    } else {
        Err(input.error(
            "an attribute in rsx goes on an `if`, a `match` or a match arm: \
             `#[once] if let … { … }`, `#[once] match … { … }`",
        ))
    }
}

/// Parse the outer attributes rsx accepts on an `if`, a `match` or a match arm,
/// and return whether `#[once]` was among them (issue #2105).
///
/// `#[once]` keeps a branch whose pattern binds a value **built once per
/// selection**: it keeps the value it bound when it was built instead of being
/// rebuilt when that value changes. Any other attribute is an error.
fn parse_once_marker(input: ParseStream) -> Result<bool> {
    let mut once = false;
    for attr in input.call(syn::Attribute::parse_outer)? {
        if attr.path().is_ident("once") && matches!(attr.meta, syn::Meta::Path(_)) {
            once = true;
        } else {
            return Err(syn::Error::new_spanned(
                attr,
                "rsx accepts only `#[once]` here: it keeps a branch that binds a value \
                 built once per selection instead of rebuilding it when the value changes",
            ));
        }
    }
    Ok(once)
}

/// The kind of control flow found inside a braced node, if any.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ControlFlowKind {
    If,
    For,
    Match,
}

impl ControlFlowKind {
    fn keyword(self) -> &'static str {
        match self {
            ControlFlowKind::If => "if",
            ControlFlowKind::For => "for",
            ControlFlowKind::Match => "match",
        }
    }
}

/// Parse `{ … }` in node position.
///
/// **A brace around control flow is transparent** (issue #221): `{ match x { … } }`
/// renders the same reactive `match_dom` that `match x { … }` does. It has to be,
/// because the alternative was silence — the brace used to be peeked before the
/// `if`/`for`/`match` keywords, so the construct became a plain `syn::Expr`,
/// codegen'd through `IntoNode::into_node` and evaluated **once**. The branch
/// that rendered on mount was the branch you kept, with nothing at the call site
/// to mark the difference from its unbraced twin.
///
/// The content is tried as one rsx construct on a fork, and only a clean parse
/// that consumes the whole brace commits. Everything else is the expression it
/// has always been: `{ count.to_string() }`, `{|| count.get()}`,
/// `{ section(__scope) }` never reach the trial at all, since they do not start
/// with a control-flow keyword.
///
/// Control flow whose bodies are *not* rsx — `{ if c { helper() } else { other() } }`,
/// or arms written as nested `rsx! { … }` — cannot be made reactive this way. It
/// is rejected with [`braced_control_flow_error`] rather than left silently
/// static, so no shape of braced control flow renders once in silence.
fn parse_braced_node(input: ParseStream) -> Result<RsxNode> {
    // Look inside the braces without consuming them.
    let ahead = input.fork();
    let inner;
    syn::braced!(inner in ahead);

    // Look past a leading `#[once]` (issue #2105) to the keyword.
    let probe = inner.fork();
    let _ = probe.call(syn::Attribute::parse_outer);
    let kind = if probe.peek(Token![if]) {
        Some(ControlFlowKind::If)
    } else if probe.peek(Token![for]) {
        Some(ControlFlowKind::For)
    } else if probe.peek(Token![match]) {
        Some(ControlFlowKind::Match)
    } else {
        None
    };

    let Some(kind) = kind else {
        let content;
        syn::braced!(content in input);
        return Ok(RsxNode::Expr(content.parse()?));
    };

    // Speculative parse on the fork.
    let trial_parsed = match kind {
        ControlFlowKind::If => inner.parse::<RsxIfBlock>().is_ok(),
        ControlFlowKind::For => inner.parse::<RsxForLoop>().is_ok(),
        ControlFlowKind::Match => inner.parse::<RsxMatchBlock>().is_ok(),
    };
    // Leftover tokens mean the braces hold more than the one construct, which is
    // not something we can render — treat it as a failure.
    let parses_as_rsx = trial_parsed && inner.is_empty();

    let content;
    syn::braced!(content in input);
    if parses_as_rsx {
        return match kind {
            ControlFlowKind::If => Ok(RsxNode::IfBlock(content.parse()?)),
            ControlFlowKind::For => Ok(RsxNode::ForLoop(content.parse()?)),
            ControlFlowKind::Match => Ok(RsxNode::MatchBlock(content.parse()?)),
        };
    }

    let expr: Expr = content.parse()?;
    if matches!(expr, Expr::If(_) | Expr::Match(_) | Expr::ForLoop(_)) {
        return Err(braced_control_flow_error(&expr, kind));
    }
    Ok(RsxNode::Expr(expr))
}

/// The diagnostic for braced control flow that cannot be parsed as rsx.
///
/// This is the case the transparent brace cannot rescue: the construct is
/// control flow, but its bodies are Rust expressions rather than rsx nodes, so
/// there is nothing to render reactively. Before issue #221 it compiled and went
/// stale on the first frame; now it says so, and names both ways out — the one
/// for rendering, and the one for a value.
fn braced_control_flow_error(expr: &Expr, kind: ControlFlowKind) -> syn::Error {
    let keyword = kind.keyword();
    syn::Error::new_spanned(
        expr,
        format!(
            "`{keyword}` wrapped in braces renders once and never updates.\n\
             help: for reactive markup, drop the braces — `{keyword} … {{ … }}` directly in \
             node position — and write each body as rsx (an element, a text literal, or \
             nested control flow) rather than a nested `rsx! {{ … }}` invocation\n\
             help: for a reactive *value* rather than reactive markup, wrap it in a closure \
             instead — `{{|| {keyword} … }}`"
        ),
    )
}

// ============================================================================
// If / Else If / Else
// ============================================================================

/// An `if` block in RSX with optional `else if` / `else` chains.
pub struct RsxIfBlock {
    /// The condition expression (for plain `if`) or the expression after `=` (for `if let`).
    pub condition: Expr,
    /// Whether this is an `if let` block.
    pub is_if_let: bool,
    /// The pattern for `if let` (None for plain `if`).
    pub pattern: Option<Pat>,
    /// Children to render when condition is true.
    pub then_children: Vec<RsxNode>,
    /// Optional else branch.
    pub else_branch: Option<RsxElseBranch>,
    /// `#[once]` on the `if`: no branch of the chain is rebuilt when the value
    /// its pattern bound changes (issue #2105). Set on every `else if` of a
    /// chain whose head carries it.
    pub once: bool,
}

impl RsxIfBlock {
    /// Apply `#[once]` to this `if` and every `else if` after it.
    fn mark_once(&mut self) {
        self.once = true;
        if let Some(RsxElseBranch::ElseIf(inner)) = &mut self.else_branch {
            inner.mark_once();
        }
    }
}

/// The else branch of an if block.
pub enum RsxElseBranch {
    /// `else if ...`
    ElseIf(Box<RsxIfBlock>),
    /// `else { ... }`
    Else(Vec<RsxNode>),
}

impl Parse for RsxIfBlock {
    fn parse(input: ParseStream) -> Result<Self> {
        let once = parse_once_marker(input)?;
        input.parse::<Token![if]>()?;

        // Check for `if let`
        let is_if_let = input.peek(Token![let]);
        let pattern = if is_if_let {
            input.parse::<Token![let]>()?;
            let pat = Pat::parse_multi_with_leading_vert(input)?;
            input.parse::<Token![=]>()?;
            Some(pat)
        } else {
            None
        };

        // Parse condition expression (stop before the opening brace)
        let condition = parse_expr_before_brace(input)?;

        // Parse then body
        let content;
        syn::braced!(content in input);
        let then_children = parse_rsx_children(&content)?;

        // Check for else
        let else_branch = if input.peek(Token![else]) {
            input.parse::<Token![else]>()?;
            if input.peek(Token![if]) {
                // `else if` — recurse
                Some(RsxElseBranch::ElseIf(Box::new(input.parse()?)))
            } else {
                // `else { ... }`
                let content;
                syn::braced!(content in input);
                let children = parse_rsx_children(&content)?;
                Some(RsxElseBranch::Else(children))
            }
        } else {
            None
        };

        let mut block = RsxIfBlock {
            condition,
            is_if_let,
            pattern,
            then_children,
            else_branch,
            once: false,
        };
        if once {
            block.mark_once();
        }
        Ok(block)
    }
}

// ============================================================================
// For Loop
// ============================================================================

/// A `for` loop in RSX.
pub struct RsxForLoop {
    /// The loop variable pattern (e.g., `todo` or `(i, item)`).
    pub pattern: Pat,
    /// The iterator expression (e.g., `todos.get()`).
    pub iter_expr: Expr,
    /// RSX children (the loop body).
    pub children: Vec<RsxNode>,
}

impl Parse for RsxForLoop {
    fn parse(input: ParseStream) -> Result<Self> {
        input.parse::<Token![for]>()?;

        // Parse the loop variable pattern
        let pattern = Pat::parse_single(input)?;

        input.parse::<Token![in]>()?;

        // Parse iterator expression (stop before the opening brace)
        let iter_expr = parse_expr_before_brace(input)?;

        // Parse body
        let content;
        syn::braced!(content in input);
        let children = parse_rsx_children(&content)?;

        Ok(RsxForLoop {
            pattern,
            iter_expr,
            children,
        })
    }
}

// ============================================================================
// Match Block
// ============================================================================

/// A `match` block in RSX.
pub struct RsxMatchBlock {
    /// The expression being matched.
    pub scrutinee: Expr,
    /// The match arms.
    pub arms: Vec<RsxMatchArm>,
    /// `#[once]` on the `match`: no arm is rebuilt when the value its pattern
    /// bound changes (issue #2105).
    pub once: bool,
}

/// A single arm in an RSX `match` block.
pub struct RsxMatchArm {
    /// `#[once]` on this arm: it is not rebuilt when the value it bound
    /// changes (issue #2105).
    pub once: bool,
    /// The match pattern (e.g., `0`, `Some(x)`, `_`).
    pub pattern: Pat,
    /// Optional `if` guard expression.
    pub guard: Option<Expr>,
    /// RSX children for this arm. Usually a single node; a braced body that opens
    /// with `let`, text, control flow or an element yields statement(s) + node(s),
    /// like an `if`/`for` body (see `parse_braced_arm_body`, issue #395).
    pub children: Vec<RsxNode>,
}

impl Parse for RsxMatchBlock {
    fn parse(input: ParseStream) -> Result<Self> {
        let once = parse_once_marker(input)?;
        input.parse::<Token![match]>()?;

        // Parse scrutinee expression (stop before the opening brace)
        let scrutinee = parse_expr_before_brace(input)?;

        // Parse arms
        let content;
        syn::braced!(content in input);
        let mut arms = Vec::new();
        while !content.is_empty() {
            arms.push(content.parse()?);
        }

        Ok(RsxMatchBlock {
            scrutinee,
            arms,
            once,
        })
    }
}

impl Parse for RsxMatchArm {
    fn parse(input: ParseStream) -> Result<Self> {
        let once = parse_once_marker(input)?;
        // Parse pattern (with | alternatives)
        let pattern = Pat::parse_multi_with_leading_vert(input)?;

        // Optional guard: `if expr`
        let guard = if input.peek(Token![if]) {
            input.parse::<Token![if]>()?;
            Some(parse_expr_before_fat_arrow(input)?)
        } else {
            None
        };

        // =>
        input.parse::<Token![=>]>()?;

        let children = if input.peek(token::Brace) {
            parse_braced_arm_body(input)?
        } else {
            vec![input.parse::<RsxNode>()?]
        };

        // Optional trailing comma
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }

        Ok(RsxMatchArm {
            once,
            pattern,
            guard,
            children,
        })
    }
}

/// Parse `=> { … }`, a braced arm body (issue #395).
///
/// An arm holds rsx children — several nodes, as an `if`/`for` body holds,
/// collapsed into one `NodeHandle` by `generate_children_body` — when its body
/// opens with an rsx node that is **not the whole story**:
///
/// - `let` always opens children.
/// - A string literal, `Name {` (element or component), `if`/`for`/`match` or a
///   braced interpolation `{ … }` is the *head*. When the head is followed by
///   another token that starts an rsx node ([`starts_rsx_node`]), the body is
///   children, and a typo anywhere in it is reported where it is.
/// - A literal or `Name {` head that is alone, or that fails to parse as rsx,
///   is children too (one node, or the rsx error at the typo).
/// - Everything else is the single braced node it always was: a lone control
///   flow construct (#221's transparent brace, diagnostic included), a lone
///   `{ … }`, a head followed by `.` or an operator (`"a".to_string()`,
///   `Foo { a: 1 }.into_node(__scope)`, `if … {} else {} .len()`), and every
///   body that opens with anything else — `{ section(__scope) }` (ui-zoo's
///   routing), `{a.clone()}`, `{|| …}`.
///
/// Parsing every braced arm as children would have broken those last ones:
/// `section(__scope)` is not an rsx node.
///
/// `{ Point { x: 1 } }` is a component, as `Point { x: 1 }` unbraced always
/// was. A path (`geom::Point { … }`) is not an element name and stays an
/// expression.
fn parse_braced_arm_body(input: ParseStream) -> Result<Vec<RsxNode>> {
    let ahead = input.fork();
    let inner;
    syn::braced!(inner in ahead);

    let children = |input: ParseStream| -> Result<Vec<RsxNode>> {
        let content;
        syn::braced!(content in input);
        parse_rsx_children(&content)
    };

    if inner.peek(Token![let]) {
        return children(input);
    }
    let rsx_head = inner.peek(LitStr) || (inner.peek(syn::Ident) && inner.peek2(token::Brace));
    let other_head = inner.peek(Token![if])
        || inner.peek(Token![#])
        || inner.peek(Token![for])
        || inner.peek(Token![match])
        || inner.peek(token::Brace);
    if !rsx_head && !other_head {
        return Ok(vec![input.parse::<RsxNode>()?]);
    }

    // Parse the head alone, on the fork.
    let head_ok = inner.parse::<RsxNode>().is_ok();
    let commit = if !head_ok {
        failed_head_is_rsx(input, rsx_head)
    } else if inner.is_empty() {
        rsx_head
    } else {
        starts_rsx_node(&inner)
    };

    if commit {
        children(input)
    } else {
        Ok(vec![input.parse::<RsxNode>()?])
    }
}

/// A braced arm body whose head failed to parse: should the rsx parser report
/// the error (commit to children), or does the old single-node path own it?
///
/// - A `Name {` head that is not rsx but whose whole body is one complete Rust
///   expression (`Foo { a }`, `Foo { ..Default::default() }.into_node(s)`) is
///   that expression, as it was before #395. A typo'd element is not one, so
///   it stays rsx's error, reported at the typo.
/// - A control-flow head is skipped **by tokens** (a diagnostic heuristic, run
///   only after the head has already failed): when another node follows it, the
///   author wrote a multi-node arm, and the rsx parser reports the mistake inside
///   the head where it is. A lone construct stays #221's case, diagnostic
///   included.
/// - A braced `{ … }` head falls back.
fn failed_head_is_rsx(input: ParseStream, rsx_head: bool) -> bool {
    let ahead = input.fork();
    let Ok(inner) = (|| -> Result<_> {
        let inner;
        syn::braced!(inner in ahead);
        Ok(inner)
    })() else {
        return false;
    };
    if rsx_head {
        let whole_expr = inner.parse::<Expr>().is_ok() && inner.is_empty();
        return !whole_expr;
    }
    skip_control_flow_head(&inner).is_ok() && starts_rsx_node(&inner)
}

/// Skip one `if` (with its `else` chain), `for` or `match` construct by tokens:
/// the keyword, the tokens up to its first top-level `{ … }`, and that group.
/// Mis-steps on a condition that holds a brace (`if let Foo { a } = x`), which
/// costs only the quality of a message.
fn skip_control_flow_head(input: ParseStream) -> Result<()> {
    fn up_to_block(input: ParseStream) -> Result<()> {
        while !input.is_empty() && !input.peek(token::Brace) {
            input.parse::<TokenTree>()?;
        }
        let _block;
        syn::braced!(_block in input);
        Ok(())
    }
    if input.peek(Token![if]) {
        input.parse::<Token![if]>()?;
        up_to_block(input)?;
        while input.peek(Token![else]) {
            input.parse::<Token![else]>()?;
            if input.peek(Token![if]) {
                input.parse::<Token![if]>()?;
                up_to_block(input)?;
            } else {
                let _block;
                syn::braced!(_block in input);
                break;
            }
        }
        Ok(())
    } else if input.peek(Token![for]) {
        input.parse::<Token![for]>()?;
        up_to_block(input)
    } else if input.peek(Token![match]) {
        input.parse::<Token![match]>()?;
        up_to_block(input)
    } else {
        Err(input.error("not control flow"))
    }
}

/// Whether the next token in a braced arm body starts another rsx node (or is
/// the `,` that separates two), i.e. the head before it was not the end of a
/// Rust expression such as `… .len()` or `… == d`. A bare identifier counts:
/// no Rust expression continues with one after a block or a literal, so it can
/// only be an element (perhaps missing its braces, which rsx then reports).
fn starts_rsx_node(input: ParseStream) -> bool {
    input.peek(LitStr)
        || input.peek(token::Brace)
        || input.peek(Token![if])
        || input.peek(Token![for])
        || input.peek(Token![match])
        || input.peek(Token![let])
        || input.peek(Token![,])
        || input.peek(syn::Ident)
}

// ============================================================================
// Helpers
// ============================================================================

/// Parse RSX children from a braced content stream.
pub(crate) fn parse_rsx_children(input: ParseStream) -> Result<Vec<RsxNode>> {
    let mut children = Vec::new();
    while !input.is_empty() {
        // Check for `let` statements (allowed inside control flow bodies)
        if input.peek(Token![let]) {
            children.push(RsxNode::Statement(input.parse()?));
        } else {
            children.push(input.parse()?);
        }
        // Consume optional trailing comma
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(children)
}

/// Parse an expression, stopping before the next top-level `{`.
///
/// This is needed for `if`, `for`, and `match` conditions/scrutinees where
/// `Expr::parse` would greedily consume the braces as a struct literal.
fn parse_expr_before_brace(input: ParseStream) -> Result<Expr> {
    let mut tokens = proc_macro2::TokenStream::new();
    while !input.is_empty() && !input.peek(token::Brace) {
        tokens.extend(input.parse::<TokenTree>());
    }
    if tokens.is_empty() {
        return Err(input.error("expected expression before `{`"));
    }
    syn::parse2(tokens)
}

/// Parse an expression, stopping before `=>`.
///
/// Used for match arm guard expressions.
fn parse_expr_before_fat_arrow(input: ParseStream) -> Result<Expr> {
    let mut tokens = proc_macro2::TokenStream::new();
    while !input.is_empty() && !input.peek(Token![=>]) {
        tokens.extend(input.parse::<TokenTree>());
    }
    if tokens.is_empty() {
        return Err(input.error("expected expression before `=>`"));
    }
    syn::parse2(tokens)
}

#[cfg(test)]
#[path = "node_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "node_arm_tests.rs"]
mod arm_tests;
