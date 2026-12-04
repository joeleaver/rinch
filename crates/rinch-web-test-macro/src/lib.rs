//! `#[page_test]`, used by `crates/rinch-web/tests/it/support/page_frame.rs`.

use proc_macro::TokenStream;
use quote::quote;
use syn::spanned::Spanned;

/// `#[wasm_bindgen_test]` for a module of a merged test program: the body runs
/// in the module's own page. Needs `crate::page_frame` in the program.
#[proc_macro_attribute]
pub fn page_test(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return error(
            proc_macro2::TokenStream::from(attr).span(),
            "`#[page_test]` takes no arguments",
        );
    }
    let test = syn::parse_macro_input!(item as syn::ItemFn);
    let signature = &test.sig;
    // Both roles run the test's code under the harness, so an expected panic
    // would have to be reported across them; no test needs it.
    if let Some(attr) = test
        .attrs
        .iter()
        .find(|a| a.path().is_ident("should_panic"))
    {
        return error(
            attr.span(),
            "`#[page_test]` does not support `#[should_panic]`",
        );
    }
    if !signature.inputs.is_empty() || !matches!(signature.output, syn::ReturnType::Default) {
        return error(
            signature.span(),
            "a `#[page_test]` takes no arguments and returns nothing",
        );
    }
    let (attrs, vis, name, body) = (&test.attrs, &test.vis, &signature.ident, &test.block);
    quote! {
        #[::wasm_bindgen_test::wasm_bindgen_test]
        #(#attrs)*
        #vis async fn #name() {
            crate::page_frame::run(
                ::core::module_path!(),
                ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#name)),
                || async #body,
            )
            .await
        }
    }
    .into()
}

fn error(span: proc_macro2::Span, message: &str) -> TokenStream {
    syn::Error::new(span, message).to_compile_error().into()
}
