use std::env;

use proc_macro2::{Delimiter, TokenTree};
use quote::quote;

fn codegen_path() -> proc_macro2::TokenStream {
    if env::var("CARGO_CRATE_NAME").as_deref() == Ok("lapiz_wesl") {
        quote! { crate::codegen }
    } else {
        quote! { ::lapiz_wesl::codegen }
    }
}

/// Splits a top-level token stream into individual WGSL statements or declarations.
///
/// Each item ends at a top-level `;` or `{ ... }` group (keeping `else` chains attached to `if`).
fn split_top_level_items(input: proc_macro2::TokenStream) -> Vec<proc_macro2::TokenStream> {
    let tokens = input.into_iter().collect::<Vec<_>>();
    let mut items = Vec::new();
    let mut current = Vec::new();
    let mut i = 0;

    while i < tokens.len() {
        let tok = tokens[i].clone();
        let is_semi = matches!(&tok, TokenTree::Punct(p) if p.as_char() == ';');
        let is_brace = matches!(&tok, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace);

        current.push(tok);
        i += 1;

        if is_semi {
            items.push(current.drain(..).collect());
        } else if is_brace {
            let next_is_else = matches!(
                tokens.get(i),
                Some(TokenTree::Ident(id)) if id == "else"
            );
            if !next_is_else {
                // Consume an optional trailing `;` (e.g. `struct Foo { ... };`).
                if matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == ';') {
                    i += 1;
                }
                items.push(current.drain(..).collect());
            }
        }
    }

    if !current.is_empty() {
        items.push(current.into_iter().collect());
    }

    items
}

/// Quotes one or more WGSL statements into a flat `StmtList` without an enclosing block scope.
///
/// Each top-level statement is quoted individually so `#ident` interpolation works in `let`/`var`
/// declarations as well as expressions.
#[proc_macro]
pub fn wgsl_stmts(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let items = split_top_level_items(proc_macro2::TokenStream::from(input));
    let codegen = codegen_path();
    let pushes = items.into_iter().map(|item| {
        quote! {
            stmts.push(::wesl_quote::quote_statement! { #item });
        }
    });

    quote! {{
        let mut stmts = #codegen::StmtList::new();
        #(#pushes)*
        stmts
    }}
    .into()
}

/// Quotes one or more WGSL global declarations into a `DeclList`.
///
/// Each top-level declaration is quoted individually so `#ident` interpolation works in
/// declaration names (e.g. `var #name: T;`, `fn #name() {}`).
#[proc_macro]
pub fn wgsl_decls(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let items = split_top_level_items(proc_macro2::TokenStream::from(input));
    let codegen = codegen_path();
    let pushes = items.into_iter().map(|item| {
        quote! {
            decls.push(::wesl_quote::quote_declaration! { #item });
        }
    });

    quote! {{
        let mut decls = #codegen::DeclList::new();
        #(#pushes)*
        decls
    }}
    .into()
}
