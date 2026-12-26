use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::ParseStream;
use syn::{Data, DeriveInput, Error, Fields, Ident, LitStr, Result, Token};

pub(crate) fn expand(input: TokenStream) -> TokenStream {
    match expand_inner(input) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

enum UiWidget {
    Text,
    Progress {
        label: String,
    },
    Toggle {
        label: String,
    },
    Input {
        label: String,
    },
    Button {
        id: String,
        label: String,
        style: Option<String>,
    },
}

fn expand_inner(input: TokenStream) -> Result<TokenStream> {
    let ast: DeriveInput = syn::parse2(input)?;
    let struct_ident = &ast.ident;
    let mut title = struct_ident.to_string();
    let mut mode = "layer".to_string();

    for attr in &ast.attrs {
        if !attr.path().is_ident("dialog") {
            continue;
        }
        attr.parse_args_with(|stream: ParseStream<'_>| {
            while !stream.is_empty() {
                let key: Ident = stream.parse()?;
                let _eq: Token![=] = stream.parse()?;
                match key.to_string().as_str() {
                    "title" => title = stream.parse::<LitStr>()?.value(),
                    "mode" => mode = stream.parse::<LitStr>()?.value(),
                    other => {
                        return Err(Error::new(
                            key.span(),
                            format!("unknown #[dialog] option `{other}`"),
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

    let Data::Struct(data) = &ast.data else {
        return Err(Error::new_spanned(
            ast,
            "#[derive(Dialog)] only supports structs with named fields",
        ));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(Error::new_spanned(
            ast,
            "#[derive(Dialog)] requires named fields",
        ));
    };

    let mut page_stmts = Vec::new();
    for field in &fields.named {
        let Some(ref field_ident) = field.ident else {
            continue;
        };
        let field_name = field_ident.to_string();
        let mut header: Option<String> = None;
        let mut widget: Option<UiWidget> = None;

        for attr in &field.attrs {
            if !attr.path().is_ident("ui") {
                continue;
            }
            attr.parse_args_with(|stream: ParseStream<'_>| {
                while !stream.is_empty() {
                    let key: Ident = stream.parse()?;
                    match key.to_string().as_str() {
                        "header" => {
                            let _eq: Token![=] = stream.parse()?;
                            header = Some(stream.parse::<LitStr>()?.value());
                        }
                        "text" => widget = Some(UiWidget::Text),
                        "progress" => {
                            let mut label = field_name.clone();
                            if stream.peek(Token![,]) {
                                let _c: Token![,] = stream.parse()?;
                                if !stream.is_empty() {
                                    let lk: Ident = stream.parse()?;
                                    let _eq: Token![=] = stream.parse()?;
                                    if lk == "label" {
                                        label = stream.parse::<LitStr>()?.value();
                                    }
                                }
                            }
                            widget = Some(UiWidget::Progress { label });
                        }
                        "toggle" => {
                            let mut label = field_name.clone();
                            if stream.peek(Token![,]) {
                                let _c: Token![,] = stream.parse()?;
                                if !stream.is_empty() {
                                    let lk: Ident = stream.parse()?;
                                    let _eq: Token![=] = stream.parse()?;
                                    if lk == "label" {
                                        label = stream.parse::<LitStr>()?.value();
                                    }
                                }
                            }
                            widget = Some(UiWidget::Toggle { label });
                        }
                        "input" => {
                            let mut label = field_name.clone();
                            if stream.peek(Token![,]) {
                                let _c: Token![,] = stream.parse()?;
                                if !stream.is_empty() {
                                    let lk: Ident = stream.parse()?;
                                    let _eq: Token![=] = stream.parse()?;
                                    if lk == "label" {
                                        label = stream.parse::<LitStr>()?.value();
                                    }
                                }
                            }
                            widget = Some(UiWidget::Input { label });
                        }
                        "button" => {
                            let content;
                            syn::parenthesized!(content in stream);
                            let mut id = field_name.clone();
                            let mut label = field_name.clone();
                            let mut style = None;
                            while !content.is_empty() {
                                let bk: Ident = content.parse()?;
                                let _eq: Token![=] = content.parse()?;
                                let v = content.parse::<LitStr>()?.value();
                                match bk.to_string().as_str() {
                                    "id" => id = v,
                                    "label" => label = v,
                                    "style" => style = Some(v),
                                    other => {
                                        return Err(Error::new(
                                            bk.span(),
                                            format!("unknown button option `{other}`"),
                                        ));
                                    }
                                }
                                if content.peek(Token![,]) {
                                    let _c: Token![,] = content.parse()?;
                                }
                            }
                            widget = Some(UiWidget::Button { id, label, style });
                        }
                        other => {
                            return Err(Error::new(
                                key.span(),
                                format!("unknown #[ui] option `{other}`"),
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

        if let Some(ref h) = header {
            page_stmts.push(quote! { __page = __page.header(#h); });
        }
        match widget {
            Some(UiWidget::Text) => {
                page_stmts.push(quote! { __page = __page.text(&self.#field_ident); });
            }
            Some(UiWidget::Progress { label }) => {
                page_stmts.push(quote! {
                    __page = __page.item(::freshgram::ui::Item::progress(#label, self.#field_ident));
                });
            }
            Some(UiWidget::Toggle { label }) => {
                page_stmts.push(quote! {
                    __page = __page.item(::freshgram::ui::Item::toggle(#field_name, #label, self.#field_ident));
                });
            }
            Some(UiWidget::Input { label }) => {
                page_stmts.push(quote! {
                    __page = __page.item(::freshgram::ui::Item::input(#field_name, #label, &self.#field_ident));
                });
            }
            Some(UiWidget::Button { id, label, style }) => {
                let style_expr = match style.as_deref() {
                    Some("danger") => quote! { ::freshgram::ui::ButtonStyle::Danger },
                    Some("primary") => quote! { ::freshgram::ui::ButtonStyle::Primary },
                    _ => quote! { ::freshgram::ui::ButtonStyle::Default },
                };
                page_stmts.push(quote! {
                    __page = __page.item(
                        ::freshgram::ui::Item::button(#id, #label).style(#style_expr)
                    );
                });
            }
            None => {}
        }
    }

    let window_mode = if mode == "window" {
        quote! { ::freshgram::ui::WindowMode::Window }
    } else {
        quote! { ::freshgram::ui::WindowMode::Layer }
    };

    Ok(quote! {
        impl ::freshgram::DialogSchema for #struct_ident {
            fn to_page(&self) -> ::freshgram::ui::Page {
                let mut __page = ::freshgram::ui::Page::new(#title);
                #(#page_stmts)*
                __page
            }

            fn default_mode() -> ::freshgram::ui::WindowMode {
                #window_mode
            }
        }
    })
}
