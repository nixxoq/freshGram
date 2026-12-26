use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::ParseStream;
use syn::{Data, DeriveInput, Error, Expr, Fields, Ident, LitStr, Result, Token};

pub(crate) fn expand(input: TokenStream) -> TokenStream {
    match expand_inner(input) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

fn expand_inner(input: TokenStream) -> Result<TokenStream> {
    let ast: DeriveInput = syn::parse2(input)?;
    let struct_ident = &ast.ident;
    let vis = &ast.vis;

    let Data::Struct(data) = &ast.data else {
        return Err(Error::new_spanned(
            ast,
            "#[derive(Storage)] only supports structs with named fields",
        ));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(Error::new_spanned(
            ast,
            "#[derive(Storage)] requires named fields",
        ));
    };

    let mut methods = Vec::new();
    let mut export_keys = Vec::new();
    let mut field_idents = Vec::new();

    for field in &fields.named {
        let Some(ref field_ident) = field.ident else {
            continue;
        };
        field_idents.push(field_ident);
        let field_ty = &field.ty;
        let mut key_name = field_ident.to_string();
        let mut default_expr: Option<Expr> = None;
        let mut export = false;

        for attr in &field.attrs {
            if !attr.path().is_ident("key") {
                continue;
            }
            attr.parse_args_with(|stream: ParseStream<'_>| {
                if stream.peek(LitStr) {
                    key_name = stream.parse::<LitStr>()?.value();
                    if stream.peek(Token![,]) {
                        let _c: Token![,] = stream.parse()?;
                    }
                }
                while !stream.is_empty() {
                    let opt: Ident = stream.parse()?;
                    match opt.to_string().as_str() {
                        "default" => {
                            if stream.peek(Token![=]) {
                                let _eq: Token![=] = stream.parse()?;
                                default_expr = Some(stream.parse::<Expr>()?);
                            }
                        }
                        "export" => export = true,
                        other => {
                            return Err(Error::new(
                                opt.span(),
                                format!("unknown #[key] option `{other}`"),
                            ));
                        }
                    }
                    if stream.peek(Token![,]) {
                        let _c: Token![,] = stream.parse()?;
                    }
                }
                Ok(())
            })?;
        }

        if export {
            export_keys.push(key_name.clone());
        }

        let default_fn = if let Some(expr) = default_expr {
            quote! { || (#expr).into() }
        } else {
            quote! { <#field_ty as ::std::default::Default>::default }
        };

        methods.push(quote! {
            #[must_use]
            #vis fn #field_ident<'a>(
                ctx: &'a ::freshgram::Context,
            ) -> ::freshgram::api::StorageSlot<'a, #field_ty> {
                ::freshgram::api::StorageSlot::new(ctx, #key_name, #default_fn)
            }
        });
    }

    Ok(quote! {
        impl #struct_ident {
            /// Keys marked with `export` in this storage schema.
            #vis const EXPORT_KEYS: &'static [&'static str] = &[#(#export_keys),*];

            #[expect(dead_code, reason = "Storage schema fields define key types only")]
            fn __freshgram_storage_schema_fields(&self) {
                let _ = (#(&self.#field_idents,)*);
            }

            #(#methods)*
        }
    })
}
