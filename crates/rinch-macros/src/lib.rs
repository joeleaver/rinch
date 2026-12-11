//! Procedural macros for rinch - RSX syntax and component attributes.
//!
//! Provides the `rsx!` macro and `#[component]` attribute macro for declarative
//! UI definition with fine-grained reactive rendering.
//!
//! The `rsx!` macro generates DOM construction code that creates nodes directly
//! with Effects for reactive expressions. This enables surgical DOM updates -
//! only the affected nodes are updated when signals change.

mod dom_codegen;
mod element;
mod events;
mod helpers;
mod node;
mod prop;
mod tags;

use proc_macro::TokenStream;

use node::RsxNode;

/// RSX macro for fine-grained reactive DOM construction.
///
/// This generates DOM construction code that creates nodes directly with
/// Effects for reactive expressions. Only the affected DOM nodes are updated
/// when signals change.
///
/// # Requirements
///
/// - A `__scope: &mut RenderScope` must be in scope.
///   Use `#[component]` on your function to inject this automatically.
/// - Returns a `NodeHandle`
///
/// # Example
///
/// ```ignore
/// use rinch::prelude::*;
///
/// #[component]
/// fn counter() -> NodeHandle {
///     let count = Signal::new(0);
///     let count_inc = count.clone();
///
///     rsx! {
///         div {
///             // Closure syntax {|| ...} creates reactive Effects
///             p { "Count: " {|| count.get().to_string()} }
///             button { onclick: move || count_inc.update(|n| *n += 1),
///                 "Increment"
///             }
///         }
///     }
/// }
/// ```
///
/// # Reactive Expressions
///
/// Use closure syntax `{|| expr}` for reactive text that updates when signals change:
///
/// ```ignore
/// // Static - captured once, never updates
/// p { "Count: " {count.get()} }
///
/// // Reactive - creates Effect, updates on signal change
/// p { "Count: " {|| count.get().to_string()} }
/// ```
///
/// # How It Works
///
/// The macro transforms:
/// ```ignore
/// div { p { "Count: " {|| count.get().to_string()} } }
/// ```
///
/// Into:
/// ```ignore
/// {
///     let __elem0 = __scope.create_element("div");
///     let __child0 = {
///         let __elem1 = __scope.create_element("p");
///         let __child1 = __scope.create_text("Count: ");
///         __elem1.append_child(&__child1);
///         let __text0 = __scope.create_text("");
///         let __handle = __text0.clone();
///         __scope.create_effect(move || {
///             __handle.set_text(&(|| count.get().to_string())());
///         });
///         __elem1.append_child(&__text0);
///         __elem1
///     };
///     __elem0.append_child(&__child0);
///     __elem0
/// }
/// ```
#[proc_macro]
pub fn rsx(input: TokenStream) -> TokenStream {
    // An empty body renders nothing — an empty text node. Lets a `match`/`if`
    // fallback arm be `rsx! {}` instead of `rsx! { "" }` (issue #102).
    if input.is_empty() {
        return quote::quote! { __scope.create_text("") }.into();
    }
    let node = syn::parse_macro_input!(input as RsxNode);
    let mut ctx = dom_codegen::DomCodegenContext::new();
    dom_codegen::node_to_dom(&node, &mut ctx).into()
}

/// Attribute macro for defining components.
///
/// # Two modes based on function name casing:
///
/// ## lowercase functions — simple scope injection
///
/// For lowercase function names, the macro just injects `__scope: &mut RenderScope`
/// as the first parameter. Use this for the top-level app function and helper components.
///
/// ```ignore
/// #[component]
/// fn app() -> NodeHandle {
///     rsx! { div { "Hello" } }
/// }
/// // becomes: fn app(__scope: &mut RenderScope) -> NodeHandle { ... }
/// ```
///
/// ## PascalCase functions — Component struct generation
///
/// For PascalCase function names, the macro generates a struct + `Component` trait impl,
/// making the component usable in RSX with prop syntax (just like built-in components):
///
/// ```ignore
/// #[component]
/// fn TodoItem(
///     todo: Todo,
///     on_delete: Option<Callback>,
///     children: &[NodeHandle],
/// ) -> NodeHandle {
///     rsx! { div { {todo.name.clone()} } }
/// }
///
/// // Generates:
/// // - pub struct TodoItem { pub todo: Todo, pub on_delete: Option<Callback> }
/// // - impl Component for TodoItem { ... }
/// //
/// // Use in RSX like any component:
/// // TodoItem { todo: my_todo, on_delete: || remove(id) }
/// ```
///
/// ### Rules for PascalCase components:
///
/// - Parameters become public struct fields (must be owned types, not references)
/// - `children: &[NodeHandle]` is special — wired to Component::render's children, not a field
/// - A manual `Default` impl is generated with per-field defaults for known types
///   (String, bool, Option, Vec, numeric, Callback, InputCallback).
///   Other types must impl `Default` (defaulted through `rinch_core::DefaultProp`,
///   which reports a clear, field-pointed error if `Default` is missing).
/// - `Component`, `RenderScope`, and `NodeHandle` must be in scope (via `use rinch::prelude::*`)
#[proc_macro_attribute]
pub fn component(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let func = syn::parse_macro_input!(item as syn::ItemFn);
    let name_str = func.sig.ident.to_string();

    if name_str.starts_with(|c: char| c.is_uppercase()) {
        generate_component(func).into()
    } else {
        // lowercase: just inject __scope
        let mut func = func;
        let scope_param: syn::FnArg = syn::parse_quote!(__scope: &mut RenderScope);
        func.sig.inputs.insert(0, scope_param);
        quote::quote!(#func).into()
    }
}

/// Generate a Component struct + impl from a PascalCase `#[component]` function.
fn generate_component(func: syn::ItemFn) -> proc_macro2::TokenStream {
    use quote::quote;

    let vis = &func.vis;
    let name = &func.sig.ident;
    let attrs = &func.attrs;
    let stmts = &func.block.stmts;

    // Collect struct fields and detect children parameter
    let mut fields: Vec<(Vec<syn::Attribute>, syn::Ident, Box<syn::Type>)> = Vec::new();
    let mut has_children = false;

    for param in &func.sig.inputs {
        if let syn::FnArg::Typed(pat_type) = param
            && let syn::Pat::Ident(pat_ident) = &*pat_type.pat
        {
            let param_name = pat_ident.ident.to_string();

            // children: &[NodeHandle] is special — wired to Component::render, not a field
            if param_name == "children" {
                has_children = true;
                continue;
            }

            // Reject reference types (Phase 1b) — component params must be owned
            if let syn::Type::Reference(_) = &*pat_type.ty {
                return syn::Error::new_spanned(
                    &pat_type.ty,
                    format!(
                        "Component parameter `{}` uses a reference type. \
                         Component parameters must be owned types \
                         (e.g., `String` instead of `&str`) because they are stored in a struct.",
                        param_name
                    ),
                )
                .to_compile_error();
            }

            if let Some(err) = reserved_prop_name_error(&pat_ident.ident) {
                return err.to_compile_error();
            }

            fields.push((
                pat_type.attrs.clone(),
                pat_ident.ident.clone(),
                pat_type.ty.clone(),
            ));
        }
    }

    // Struct field definitions
    let field_defs: Vec<_> = fields
        .iter()
        .map(|(attrs, ident, ty)| {
            quote! { #(#attrs)* pub #ident: #ty }
        })
        .collect();

    // Generate per-field default expressions for manual Default impl.
    // Known types get explicit defaults. Unknown types fall back to Default::default().
    let field_defaults: Vec<_> = fields
        .iter()
        .map(|(_, ident, ty)| {
            let default_expr = type_default_expr(ty);
            quote! { #ident: #default_expr }
        })
        .collect();

    // Clone self fields into local variables so the body can use param names directly
    let clone_stmts: Vec<_> = fields
        .iter()
        .map(|(_, ident, _)| {
            quote! { #[allow(unused)] let #ident = self.#ident.clone(); }
        })
        .collect();

    // Name the children param in Component::render based on whether the component uses it
    let children_param = if has_children {
        quote! { children }
    } else {
        quote! { _children }
    };

    quote! {
        #(#attrs)*
        #vis struct #name {
            #(#field_defs,)*
        }

        impl ::std::default::Default for #name {
            fn default() -> Self {
                Self {
                    #(#field_defaults,)*
                }
            }
        }

        impl ::std::fmt::Debug for #name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.debug_struct(stringify!(#name)).finish_non_exhaustive()
            }
        }

        impl Component for #name {
            fn render(&self, __scope: &mut RenderScope, #children_param: &[NodeHandle]) -> NodeHandle {
                #(#clone_stmts)*
                #(#stmts)*
            }
        }
    }
}

/// The error for a prop named like something `rsx!` takes for itself at a
/// component's call site, or `None` for an ordinary name (issue #3304).
///
/// At a call site `rsx!` routes `style:` and `class:` to the rendered root,
/// `ref:` to a binding of the root, `key:` to the enclosing `for`, and a style shorthand (`w`, `p`, `top`, `display`…)
/// to a `set_style` on the root. It decides from the name's tokens alone: a
/// procedural macro cannot see which fields the component's struct has. A
/// prop of one of those names could therefore never be set from `rsx!`, and
/// the value written for it was silently applied as a style instead. Refused
/// here, where the prop is declared and can be renamed.
fn reserved_prop_name_error(ident: &syn::Ident) -> Option<syn::Error> {
    // `r#ref` is how a `ref` prop would have to be spelled.
    let name = syn::ext::IdentExt::unraw(ident).to_string();
    let routed_to = if let Some(css) = helpers::expand_style_shorthand(&name) {
        format!(
            "the style shorthand for `{}` on the component's root element",
            css.join("` and `")
        )
    } else if name == "style" {
        "the component's root element's `style`".to_string()
    } else if name == "class" {
        "the component's root element's `class`".to_string()
    } else if name == "ref" {
        "the binding of the component's rendered root".to_string()
    } else if name == "key" {
        "the keyed reconciliation of the enclosing `for` loop".to_string()
    } else {
        return None;
    };
    Some(syn::Error::new_spanned(
        ident,
        format!(
            "component prop `{name}` cannot be set from `rsx!`: at a call site \
             `{name}:` is {routed_to}, so a value written for this prop would never \
             reach it. Rename the prop (for example `{name}_value`); the reserved \
             names are `style`, `class`, `ref`, `key` and the style shorthands (`w`, `h`, `p`, `m`, \
             `top`, `left`, `display`, `pos`, …)"
        ),
    ))
}

/// Get a default expression for a type based on token-level analysis.
///
/// Known types get explicit defaults:
/// - `String` → `String::new()`
/// - `bool` → `false`
/// - `Option<T>` → `None`
/// - `Vec<T>` → `Vec::new()`
/// - Integer types → `0`
/// - Float types → `0.0`
/// - `Callback` → no-op callback
/// - `InputCallback` → no-op callback
/// - `Signal<T>` → `Signal::new(T::default())` (requires `T: Default`)
/// - `Memo<T>` → `Memo::new(<T as DefaultProp>::default_prop)` (requires `T: Default`)
///
/// Unrecognized types are defaulted through `rinch_core::DefaultProp` (a blanket
/// impl over `T: Default`), spanned at the field so a missing `Default` reports a
/// clear, field-pointed error instead of a bare `E0277` in generated code.
fn type_default_expr(ty: &syn::Type) -> proc_macro2::TokenStream {
    use quote::{quote, quote_spanned};
    use syn::spanned::Spanned;

    if let syn::Type::Path(type_path) = ty
        && let Some(segment) = type_path.path.segments.last()
    {
        let type_name = segment.ident.to_string();
        match type_name.as_str() {
            "String" => return quote! { String::new() },
            "bool" => return quote! { false },
            "Option" => return quote! { None },
            "Vec" => return quote! { Vec::new() },
            "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64"
            | "i128" | "isize" => return quote! { 0 },
            "f32" => return quote! { 0.0f32 },
            "f64" => return quote! { 0.0f64 },
            "Callback" => return quote! { Callback::new(|| {}) },
            "InputCallback" => return quote! { InputCallback::new(|_: String| {}) },
            "Signal" => {
                if let Some(inner) = generic_arg(&segment.arguments) {
                    // The inner `T` must impl Default (route it through DefaultProp
                    // so a missing `Default` on `T` gets the actionable message).
                    return quote_spanned! { inner.span() =>
                        Signal::new(<#inner as rinch::core::DefaultProp>::default_prop())
                    };
                }
            }
            "Memo" => {
                if let Some(inner) = generic_arg(&segment.arguments) {
                    // The function itself, not `|| f()`: the tokens carry the
                    // field's span, so clippy reads them as the app's own code
                    // and a closure that only calls a function trips
                    // `clippy::redundant_closure` there (issue #3303).
                    return quote_spanned! { inner.span() =>
                        Memo::new(<#inner as rinch::core::DefaultProp>::default_prop)
                    };
                }
            }
            _ => {}
        }
    }

    // Unrecognized type: default it through `DefaultProp` (a blanket impl over
    // `T: Default`). Spanning the call at the field's type means a prop type that
    // forgets `Default` fails with rinch's `#[diagnostic::on_unimplemented]`
    // message pointed right at the offending field, not deep in generated code.
    quote_spanned! { ty.span() =>
        <#ty as rinch::core::DefaultProp>::default_prop()
    }
}

/// Extract the first generic type argument from a path-segment's `<T, ...>`.
fn generic_arg(args: &syn::PathArguments) -> Option<&syn::Type> {
    if let syn::PathArguments::AngleBracketed(ab) = args {
        for arg in &ab.args {
            if let syn::GenericArgument::Type(ty) = arg {
                return Some(ty);
            }
        }
    }
    None
}

#[cfg(test)]
mod component_tests {
    use super::{reserved_prop_name_error, type_default_expr};

    fn ident(name: &str) -> syn::Ident {
        syn::Ident::new(name, proc_macro2::Span::call_site())
    }

    /// #3304: a prop `rsx!` would route elsewhere at every call site is refused
    /// where it is declared, naming what the name means there.
    #[test]
    fn a_prop_named_like_a_shorthand_style_or_key_is_refused() {
        for (name, says) in [
            ("top", "style shorthand for `top`"),
            ("w", "style shorthand for `width`"),
            ("p", "style shorthand for `padding`"),
            ("px", "`padding-left` and `padding-right`"),
            ("display", "style shorthand for `display`"),
            ("pos", "style shorthand for `position`"),
            ("style", "root element's `style`"),
            ("class", "root element's `class`"),
            ("key", "keyed reconciliation"),
        ] {
            let err = reserved_prop_name_error(&ident(name))
                .unwrap_or_else(|| panic!("`{name}` must be refused"))
                .to_string();
            assert!(err.contains(&format!("component prop `{name}`")), "{err}");
            assert!(err.contains(says), "{name}: {err}");
            assert!(err.contains("Rename the prop"), "{err}");
        }
        // `ref` is a keyword, so the prop would be spelled `r#ref`.
        let raw = syn::Ident::new_raw("ref", proc_macro2::Span::call_site());
        let err = reserved_prop_name_error(&raw)
            .expect("`r#ref` must be refused")
            .to_string();
        assert!(err.contains("component prop `ref`"), "{err}");
        assert!(
            err.contains("binding of the component's rendered root"),
            "{err}"
        );
    }

    /// Every other name is an ordinary prop, the near misses included.
    #[test]
    fn an_ordinary_prop_name_is_not_refused() {
        for name in [
            "ceiling",
            "title",
            "onclick",
            "value_fn",
            "padding",
            "width",
            "class_name",
            "classes",
            "refs",
            "keys",
            "top_value",
            "children",
        ] {
            assert!(reserved_prop_name_error(&ident(name)).is_none(), "{name}");
        }
    }

    /// #3303: a `Memo` prop defaults through the function itself, not a
    /// closure that only calls it (which clippy's `redundant_closure` flags in
    /// the app, where the tokens are spanned).
    #[test]
    fn a_memo_default_is_the_function_not_a_closure() {
        let ty: syn::Type = syn::parse_quote!(Memo<f64>);
        let out = type_default_expr(&ty).to_string();
        assert!(!out.contains('|'), "{out}");
        assert!(
            out.contains("Memo :: new (< f64 as rinch :: core :: DefaultProp > :: default_prop)"),
            "{out}"
        );
    }
}

#[cfg(test)]
mod component_expansion_tests {
    /// #3304, through the whole `#[component]` expansion: the declaration
    /// fails, at the prop, and no struct is generated for a call site to
    /// silently take the value from.
    #[test]
    fn a_pascal_case_component_with_a_shorthand_prop_does_not_expand() {
        let func: syn::ItemFn = syn::parse_quote! {
            pub fn Plot(top: Memo<f64>, label: String) -> NodeHandle {
                rsx! { div {} }
            }
        };
        let out = super::generate_component(func).to_string();
        assert!(out.contains("compile_error"), "{out}");
        assert!(out.contains("component prop `top`"), "{out}");
        assert!(!out.contains("struct Plot"), "{out}");
    }

    /// A component whose props are all ordinary names expands as before.
    #[test]
    fn a_pascal_case_component_with_ordinary_props_expands() {
        let func: syn::ItemFn = syn::parse_quote! {
            pub fn Plot(ceiling: Memo<f64>, label: String) -> NodeHandle {
                rsx! { div {} }
            }
        };
        let out = super::generate_component(func).to_string();
        assert!(!out.contains("compile_error"), "{out}");
        assert!(out.contains("struct Plot"), "{out}");
    }
}
