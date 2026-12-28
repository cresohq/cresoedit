// Modified for creso-kit; see kit/ORIGIN.md.
use proc_macro::TokenStream;
use proc_macro2::Ident;
use quote::quote;
use syn::{DeriveInput, Token};

pub(crate) fn derive_action(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as DeriveInput);

    let struct_name = &input.ident;
    let mut namespace = None;
    /*
    *
    * #[action()]
    * Struct Foo {
    *  bar: bool // is bar considered an attribute
    }
    */
    for attr in &input.attrs {
        if attr.path().is_ident("action") {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("namespace") {
                    if namespace.is_some() {
                        return Err(meta.error("'namespace' argument specified multiple times"));
                    }
                    meta.input.parse::<Token![=]>()?;
                    let ident: Ident = meta.input.parse()?;
                    namespace = Some(ident.to_string());
                } else {
                    return Err(meta.error(format!(
                        "'{:?}' argument not recognized, expected 'namespace'",
                        meta.path
                    )));
                }
                Ok(())
            })
            .unwrap_or_else(|e| panic!("in #[action] attribute: {}", e));
        }
    }

    let name = struct_name.to_string();
    let full_name = if let Some(namespace) = namespace {
        format!("{namespace}::{name}")
    } else {
        name
    };

    TokenStream::from(quote! {
        impl ::gpui::Action for #struct_name {
            fn name(&self) -> &'static str {
                #full_name
            }

            fn partial_eq(&self, action: &dyn ::gpui::Action) -> bool {
                action
                    .as_any()
                    .downcast_ref::<Self>()
                    .map_or(false, |a| self == a)
            }

            fn boxed_clone(&self) -> Box<dyn ::gpui::Action> {
                Box::new(self.clone())
            }
        }
    })
}
