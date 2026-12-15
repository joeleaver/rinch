//! What `rsx!`'s capture analyses can read inside a macro invocation.
//!
//! `syn` models a macro body as an opaque token stream, so a name used only
//! inside `format!("{:?}", chip)` is invisible to a walk over the syntax
//! tree. Two walks read macro bodies, under different rules:
//!
//! - [`super::item_places`] may over-report (a place it invents costs a clone
//!   of an item known to be `Clone`), so it reads every body that parses as
//!   expressions, and spells out any other.
//! - [`super::captures`] must not invent a name (a shadow `let x =
//!   Clone::clone(&x);` of something that is not a variable is a new compile
//!   error), so it reads only the std macros in [`known_macro`], whose
//!   arguments are known to be expressions, format strings and named format
//!   arguments (issue #3574). A bare `format!` may be a user's `macro_rules!`
//!   of that name, which the macro cannot see, so a body std's macro would
//!   reject is not read either (issue #3585): it is not std's.

use syn::parse::{ParseStream, Parser};
use syn::punctuated::Punctuated;

/// The std macros whose format string sits at a known argument position.
const FORMAT_MACROS: &[(&str, usize)] = &[
    ("format", 0),
    ("format_args", 0),
    ("print", 0),
    ("println", 0),
    ("eprint", 0),
    ("eprintln", 0),
    ("panic", 0),
    ("unreachable", 0),
    ("todo", 0),
    ("unimplemented", 0),
    ("assert", 1),
    ("debug_assert", 1),
    ("write", 1),
    ("writeln", 1),
    ("assert_eq", 2),
    ("assert_ne", 2),
    ("debug_assert_eq", 2),
    ("debug_assert_ne", 2),
];

/// Where the format string of a macro named `name` is, if it is one of
/// [`FORMAT_MACROS`].
pub(crate) fn format_string_position(name: &str) -> Option<usize> {
    FORMAT_MACROS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, at)| *at)
}

/// The names a format string captures inline: `{name}`, `{name:?}`, and a
/// width or precision taken from a variable (`{:>width$}`, `{:.prec$}`).
/// Positional arguments (`{0}`, `{:1$}`) and `{{` are not names.
pub(crate) fn format_string_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        rest = &rest[open + 1..];
        if let Some(stripped) = rest.strip_prefix('{') {
            rest = stripped; // `{{` is a literal brace
            continue;
        }
        let end = rest.find('}').unwrap_or(rest.len());
        let (arg, spec) = match rest[..end].split_once(':') {
            Some((arg, spec)) => (arg, spec),
            None => (&rest[..end], ""),
        };
        push_name(arg.trim(), &mut names);
        // Every `ident$` of the spec names a variable.
        let mut spec_rest = spec;
        while let Some(dollar) = spec_rest.find('$') {
            let before = &spec_rest[..dollar];
            let start = before
                .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
                .map_or(0, |i| i + 1);
            push_name(&before[start..], &mut names);
            spec_rest = &spec_rest[dollar + 1..];
        }
        rest = &rest[end..];
    }
    names
}

/// Push `word` if it is an identifier rather than empty or a position.
fn push_name(word: &str, names: &mut Vec<String>) {
    let mut chars = word.chars();
    let starts = chars.next().is_some_and(|c| c.is_alphabetic() || c == '_');
    if starts && chars.all(|c| c.is_alphanumeric() || c == '_') && !names.iter().any(|n| n == word)
    {
        names.push(word.to_string());
    }
}

/// The std macros that, in edition 2015 and 2018, also take one message that
/// is not a string literal (`panic!(msg)`), which later editions only warn
/// about.
const BARE_MESSAGE_MACROS: &[&str] = &["panic", "assert", "debug_assert", "unreachable"];

/// How [`super::captures`] reads a known std macro's body.
pub(crate) enum KnownMacro {
    /// Comma-separated expressions, a format string at the given position
    /// (if any), and `name = value` arguments after it. `bare_message`: the
    /// format string may be a lone expression instead
    /// ([`BARE_MESSAGE_MACROS`]).
    Args {
        format_at: Option<usize>,
        bare_message: bool,
    },
    /// `vec![a, b]` or `vec![elem; n]`.
    Vec,
    /// `matches!(scrutinee, pattern)`: only the scrutinee is an expression.
    Matches,
}

/// The std macro `mac` invokes, if its arguments are known to be expressions.
/// A path is taken as std's when it is a bare name or starts with `std`,
/// `core` or `alloc`.
pub(crate) fn known_macro(mac: &syn::Macro) -> Option<KnownMacro> {
    let segments = &mac.path.segments;
    let first = segments.first()?.ident.to_string();
    if segments.len() > 1 && !matches!(first.as_str(), "std" | "core" | "alloc") {
        return None;
    }
    let name = segments.last()?.ident.to_string();
    if let Some(at) = format_string_position(&name) {
        return Some(KnownMacro::Args {
            format_at: Some(at),
            bare_message: BARE_MESSAGE_MACROS.contains(&name.as_str()),
        });
    }
    match name.as_str() {
        "dbg" => Some(KnownMacro::Args {
            format_at: None,
            bare_message: false,
        }),
        "vec" => Some(KnownMacro::Vec),
        "matches" => Some(KnownMacro::Matches),
        _ => None,
    }
}

/// The arguments of a known macro that are expressions, in order; `None` when
/// the body is not one std's macro of that kind accepts (issue #3585).
pub(crate) fn known_macro_args(mac: &syn::Macro, kind: &KnownMacro) -> Option<Vec<syn::Expr>> {
    match kind {
        KnownMacro::Args {
            format_at,
            bare_message,
        } => {
            let parser = Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
            let args: Vec<syn::Expr> = mac.parse_body_with(parser).ok()?.into_iter().collect();
            match format_at {
                Some(at) if !fits_std_format(&args, *at, *bare_message) => None,
                _ => Some(args),
            }
        }
        KnownMacro::Vec => {
            let parser = |input: ParseStream| {
                let first: syn::Expr = input.parse()?;
                if input.parse::<Option<syn::Token![;]>>()?.is_some() {
                    let count: syn::Expr = input.parse()?;
                    return Ok(vec![first, count]);
                }
                let mut args = vec![first];
                while input.parse::<Option<syn::Token![,]>>()?.is_some() && !input.is_empty() {
                    args.push(input.parse()?);
                }
                Ok(args)
            };
            if mac.tokens.is_empty() {
                return Some(Vec::new());
            }
            parser.parse2(mac.tokens.clone()).ok()
        }
        KnownMacro::Matches => {
            // `matches!(scrutinee, pattern $(if guard)? $(,)?)`, as std reads it.
            let parser = |input: ParseStream| {
                let scrutinee: syn::Expr = input.parse()?;
                input.parse::<syn::Token![,]>()?;
                // The pattern (and guard) bind their own names.
                syn::Pat::parse_multi_with_leading_vert(input)?;
                if input.parse::<Option<syn::Token![if]>>()?.is_some() {
                    input.parse::<syn::Expr>()?;
                }
                input.parse::<Option<syn::Token![,]>>()?;
                Ok(vec![scrutinee])
            };
            parser.parse2(mac.tokens.clone()).ok()
        }
    }
}

/// Whether `args` are arguments std's format macros accept with the format
/// string at `at`: a string literal there (or a macro, such as `concat!`,
/// that expands to one), and no positional argument after a named one.
///
/// Only what std rejects outright is refused, so a body this turns away never
/// compiled against std's macro: skipping it cannot drop a shadow that code
/// compiling today needs. A body with no argument at `at` is left to std.
fn fits_std_format(args: &[syn::Expr], at: usize, bare_message: bool) -> bool {
    let Some(format) = args.get(at) else {
        return true;
    };
    // A `$fmt:expr` fragment reaches the body wrapped in an invisible group.
    let mut format = format;
    while let syn::Expr::Group(group) = format {
        format = &group.expr;
    }
    let literal = matches!(
        format,
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(_),
            ..
        }) | syn::Expr::Macro(_)
    );
    if !literal && !(bare_message && args.len() == at + 1) {
        return false;
    }
    let mut named = false;
    for arg in &args[at + 1..] {
        let is_named = matches!(arg, syn::Expr::Assign(assign)
            if matches!(&*assign.left, syn::Expr::Path(path) if path.path.get_ident().is_some()));
        if named && !is_named {
            return false;
        }
        named |= is_named;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::format_string_names;

    #[test]
    fn inline_names_and_spec_variables_are_read() {
        assert_eq!(
            format_string_names("{a} {b:?} {c:>w$.p$}"),
            ["a", "b", "c", "w", "p"]
        );
    }

    #[test]
    fn positions_braces_and_empty_arguments_are_not_names() {
        assert!(format_string_names("{} {0} {:1$} {{x}} {:?}").is_empty());
    }
}
