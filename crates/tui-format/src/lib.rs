//! Compile Rust's formatting of individual values while allowing a translation
//! to move those values. The translated text is never a Rust format string.
use proc_macro::TokenStream;
use quote::quote;
use syn::{punctuated::Punctuated, Expr, Lit, Token};

#[proc_macro]
pub fn tr_format(input: TokenStream) -> TokenStream {
    let args = syn::parse_macro_input!(input with Punctuated::<Expr, Token![,]>::parse_terminated);
    let mut args = args.iter();
    let Some(Expr::Lit(syn::ExprLit {
        lit: Lit::Str(text),
        ..
    })) = args.next()
    else {
        return "compile_error!(\"expected literal message\")"
            .parse()
            .unwrap();
    };
    let source = text.value();
    let mut fields = Vec::new();
    for part in source.split('{').skip(1) {
        let (field, _) = part.split_once('}').expect("unclosed message field");
        let name = field.split(':').next().unwrap();
        let format = format!("{{{field}}}");
        if name.is_empty() {
            let value = args.next().expect("missing message argument");
            fields.push(quote! { (#format, format_args!(#format, #value)) });
        } else {
            let name = syn::Ident::new(name, text.span());
            fields.push(quote! { (#format, format_args!(#format, #name = #name)) });
        }
    }
    assert!(args.next().is_none(), "unused message argument");
    quote! { crate::tui::i18n::format_message(#text, &[#(#fields),*]) }.into()
}
