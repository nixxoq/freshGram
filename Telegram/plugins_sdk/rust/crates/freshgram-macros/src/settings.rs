use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::ParseStream;
use syn::{Data, DeriveInput, Error, Expr, Fields, Ident, LitInt, LitStr, Result, Token};

pub(crate) fn expand_settings(input: TokenStream) -> TokenStream {
    match expand_settings_inner(input) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

pub(crate) fn expand_setting_option(input: TokenStream) -> TokenStream {
    match expand_setting_option_inner(input) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

#[derive(Default)]
struct FieldSetting {
    header: Option<String>,
    kind: Option<WidgetKind>,
    label: Option<String>,
    hint: Option<String>,
    placeholder: Option<String>,
    key: Option<String>,
    default_expr: Option<Expr>,
    secret: bool,
    multiline: bool,
    export: bool,
}

enum WidgetKind {
    Toggle,
    Input,
    Slider { min: i64, max: i64, step: i64 },
    Select,
    Chat,
}

fn expand_settings_inner(input: TokenStream) -> Result<TokenStream> {
    let ast: DeriveInput = syn::parse2(input)?;
    let struct_ident = &ast.ident;
    let mut title = struct_ident.to_string();

    for attr in &ast.attrs {
        if attr.path().is_ident("settings") {
            attr.parse_args_with(|stream: ParseStream<'_>| {
                while !stream.is_empty() {
                    let key: Ident = stream.parse()?;
                    let _eq: Token![=] = stream.parse()?;
                    if key == "title" {
                        title = stream.parse::<LitStr>()?.value();
                    } else {
                        return Err(Error::new(
                            key.span(),
                            format!("unknown #[settings] option `{key}`"),
                        ));
                    }
                    if stream.peek(Token![,]) {
                        let _c: Token![,] = stream.parse()?;
                    }
                }
                Ok(())
            })?;
        }
    }

    let Data::Struct(data) = &ast.data else {
        return Err(Error::new_spanned(
            ast,
            "#[derive(Settings)] only supports structs with named fields",
        ));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(Error::new_spanned(
            ast,
            "#[derive(Settings)] requires named fields",
        ));
    };

    let mut load_fields = Vec::new();
    let mut save_stmts = Vec::new();
    let mut page_stmts = Vec::new();
    let mut apply_arms = Vec::new();
    let mut export_keys = Vec::new();

    for field in &fields.named {
        let Some(ref field_ident) = field.ident else {
            continue;
        };
        let field_name = field_ident.to_string();
        let field_ty = &field.ty;
        let mut spec = FieldSetting::default();

        for attr in &field.attrs {
            if !attr.path().is_ident("setting") {
                continue;
            }
            attr.parse_args_with(|stream: ParseStream<'_>| {
                while !stream.is_empty() {
                    let key: Ident = stream.parse()?;
                    match key.to_string().as_str() {
                        "header" => {
                            let _eq: Token![=] = stream.parse()?;
                            spec.header = Some(stream.parse::<LitStr>()?.value());
                        }
                        "toggle" => spec.kind = Some(WidgetKind::Toggle),
                        "input" => spec.kind = Some(WidgetKind::Input),
                        "select" => spec.kind = Some(WidgetKind::Select),
                        "chat" => spec.kind = Some(WidgetKind::Chat),
                        "slider" => {
                            let content;
                            syn::parenthesized!(content in stream);
                            let (mut min, mut max, mut step) = (0i64, 100i64, 1i64);
                            while !content.is_empty() {
                                let sk: Ident = content.parse()?;
                                let _eq: Token![=] = content.parse()?;
                                let val: i64 = content.parse::<LitInt>()?.base10_parse()?;
                                match sk.to_string().as_str() {
                                    "min" => min = val,
                                    "max" => max = val,
                                    "step" => step = val,
                                    other => {
                                        return Err(Error::new(
                                            sk.span(),
                                            format!("unknown slider parameter `{other}`"),
                                        ));
                                    }
                                }
                                if content.peek(Token![,]) {
                                    let _c: Token![,] = content.parse()?;
                                }
                            }
                            spec.kind = Some(WidgetKind::Slider { min, max, step });
                        }
                        "label" => {
                            let _eq: Token![=] = stream.parse()?;
                            spec.label = Some(stream.parse::<LitStr>()?.value());
                        }
                        "hint" => {
                            let _eq: Token![=] = stream.parse()?;
                            spec.hint = Some(stream.parse::<LitStr>()?.value());
                        }
                        "placeholder" => {
                            let _eq: Token![=] = stream.parse()?;
                            spec.placeholder = Some(stream.parse::<LitStr>()?.value());
                        }
                        "key" => {
                            let _eq: Token![=] = stream.parse()?;
                            spec.key = Some(stream.parse::<LitStr>()?.value());
                        }
                        "default" => {
                            let _eq: Token![=] = stream.parse()?;
                            spec.default_expr = Some(stream.parse::<Expr>()?);
                        }
                        "secret" => spec.secret = true,
                        "multiline" => spec.multiline = true,
                        "export" => spec.export = true,
                        other => {
                            return Err(Error::new(
                                key.span(),
                                format!("unknown #[setting] option `{other}`"),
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

        let storage_key = spec.key.unwrap_or_else(|| format!("settings.{field_name}"));
        let label = spec.label.unwrap_or_else(|| field_name.clone());
        let fallback = if let Some(expr) = spec.default_expr {
            quote! { (#expr).into() }
        } else {
            quote! { <#field_ty as ::std::default::Default>::default() }
        };

        if spec.export {
            export_keys.push(storage_key.clone());
        }

        if let Some(ref header) = spec.header {
            page_stmts.push(quote! {
                __page = __page.header(#header);
            });
        }

        match spec.kind {
            Some(WidgetKind::Toggle) => {
                load_fields.push(quote! {
                    #field_ident: __ctx.storage().get::<bool>(#storage_key)?.unwrap_or_else(|| #fallback)
                });
                save_stmts.push(quote! {
                    __ctx.storage().set(#storage_key, &self.#field_ident)?;
                });
                let hint_call = spec.hint.as_ref().map(|h| quote! { .hint(#h) });
                page_stmts.push(quote! {
                    __page = __page.item(
                        ::freshgram::ui::Item::toggle(#field_name, #label, self.#field_ident)
                            #hint_call
                    );
                });
                apply_arms.push(quote! {
                    #field_name => {
                        if let ::std::option::Option::Some(__v) = __ev.value.as_bool() {
                            self.#field_ident = __v;
                            __ctx.storage().set(#storage_key, &self.#field_ident)?;
                            return ::std::result::Result::Ok(true);
                        }
                    }
                });
            }
            Some(WidgetKind::Input) => {
                load_fields.push(quote! {
                    #field_ident: __ctx.storage().get::<String>(#storage_key)?.unwrap_or_else(|| #fallback)
                });
                save_stmts.push(quote! {
                    __ctx.storage().set(#storage_key, &self.#field_ident)?;
                });
                let ph_call = spec
                    .placeholder
                    .as_ref()
                    .map(|p| quote! { .placeholder(#p) });
                let hint_call = spec.hint.as_ref().map(|h| quote! { .hint(#h) });
                let secret_flag = spec.secret;
                let multiline_flag = spec.multiline;
                page_stmts.push(quote! {
                    __page = __page.item(
                        ::freshgram::ui::Item::input(#field_name, #label, &self.#field_ident)
                            .secret(#secret_flag)
                            .multiline(#multiline_flag)
                            #ph_call
                            #hint_call
                    );
                });
                apply_arms.push(quote! {
                    #field_name => {
                        if let ::std::option::Option::Some(__v) = __ev.value.as_str() {
                            self.#field_ident = __v.to_string();
                            __ctx.storage().set(#storage_key, &self.#field_ident)?;
                            return ::std::result::Result::Ok(true);
                        }
                    }
                });
            }
            Some(WidgetKind::Slider { min, max, step }) => {
                load_fields.push(quote! {
                    #field_ident: __ctx.storage().get::<i64>(#storage_key)?.unwrap_or_else(|| #fallback)
                });
                save_stmts.push(quote! {
                    __ctx.storage().set(#storage_key, &self.#field_ident)?;
                });
                let hint_call = spec.hint.as_ref().map(|h| quote! { .hint(#h) });
                page_stmts.push(quote! {
                    __page = __page.item(
                        ::freshgram::ui::Item::slider(#field_name, #label, self.#field_ident, #min, #max, #step)
                            #hint_call
                    );
                });
                apply_arms.push(quote! {
                    #field_name => {
                        if let ::std::option::Option::Some(__v) = __ev.value.as_i64() {
                            self.#field_ident = __v;
                            __ctx.storage().set(#storage_key, &self.#field_ident)?;
                            return ::std::result::Result::Ok(true);
                        }
                    }
                });
            }
            Some(WidgetKind::Select) => {
                load_fields.push(quote! {
                    #field_ident: __ctx.storage()
                        .get::<String>(#storage_key)?
                        .and_then(|__s| <#field_ty as ::freshgram::SettingOption>::from_option_id(&__s))
                        .unwrap_or_else(|| #fallback)
                });
                save_stmts.push(quote! {
                    __ctx.storage().set(
                        #storage_key,
                        &::freshgram::SettingOption::option_id(&self.#field_ident),
                    )?;
                });
                let hint_call = spec.hint.as_ref().map(|h| quote! { .hint(#h) });
                page_stmts.push(quote! {
                    __page = __page.item(
                        ::freshgram::ui::Item::select(
                            #field_name,
                            #label,
                            ::freshgram::SettingOption::option_id(&self.#field_ident),
                            <#field_ty as ::freshgram::SettingOption>::options(),
                        )
                        #hint_call
                    );
                });
                apply_arms.push(quote! {
                    #field_name => {
                        if let ::std::option::Option::Some(__s) = __ev.value.as_str() {
                            if let ::std::option::Option::Some(__parsed) =
                                <#field_ty as ::freshgram::SettingOption>::from_option_id(__s)
                            {
                                self.#field_ident = __parsed;
                                __ctx.storage().set(#storage_key, &__s)?;
                                return ::std::result::Result::Ok(true);
                            }
                        }
                    }
                });
            }
            Some(WidgetKind::Chat) => {
                load_fields.push(quote! {
                    #field_ident: __ctx.storage()
                        .get::<i64>(#storage_key)?
                        .filter(|__id| *__id != 0)
                        .map(::freshgram::ChatId)
                });
                save_stmts.push(quote! {
                    match self.#field_ident {
                        ::std::option::Option::Some(__id) => __ctx.storage().set(#storage_key, &__id.0)?,
                        ::std::option::Option::None => __ctx.storage().delete(#storage_key)?,
                    }
                });
                let hint_call = spec.hint.as_ref().map(|h| quote! { .hint(#h) });
                page_stmts.push(quote! {
                    __page = __page.item(
                        ::freshgram::ui::Item::chat(#field_name, #label, self.#field_ident.map(|__c| __c.0).unwrap_or(0))
                            #hint_call
                    );
                });
                apply_arms.push(quote! {
                    #field_name => {
                        if let ::std::option::Option::Some(__id) = __ev.value.as_i64() {
                            self.#field_ident = if __id == 0 {
                                ::std::option::Option::None
                            } else {
                                ::std::option::Option::Some(::freshgram::ChatId(__id))
                            };
                            __ctx.storage().set(#storage_key, &__id)?;
                            return ::std::result::Result::Ok(true);
                        }
                    }
                });
            }
            None => {
                load_fields.push(quote! {
                    #field_ident: #fallback
                });
            }
        }
    }

    Ok(quote! {
        impl ::freshgram::SettingsSchema for #struct_ident {
            const EXPORT_KEYS: &'static [&'static str] = &[#(#export_keys),*];

            fn load(__ctx: &::freshgram::Context) -> ::freshgram::Result<Self> {
                ::std::result::Result::Ok(Self {
                    #(#load_fields),*
                })
            }

            fn save(&self, __ctx: &::freshgram::Context) -> ::freshgram::Result<()> {
                #(#save_stmts)*
                ::std::result::Result::Ok(())
            }

            fn to_page(&self) -> ::freshgram::ui::Page {
                let mut __page = ::freshgram::ui::Page::new(#title);
                #(#page_stmts)*
                __page
            }

            fn apply_event(
                &mut self,
                __ev: &::freshgram::events::SettingEvent,
                __ctx: &::freshgram::Context,
            ) -> ::freshgram::Result<bool> {
                match __ev.id.as_str() {
                    #(#apply_arms)*
                    _ => {}
                }
                ::std::result::Result::Ok(false)
            }
        }
    })
}

fn expand_setting_option_inner(input: TokenStream) -> Result<TokenStream> {
    let ast: DeriveInput = syn::parse2(input)?;
    let enum_ident = &ast.ident;
    let Data::Enum(data) = &ast.data else {
        return Err(Error::new_spanned(
            ast,
            "#[derive(SettingOption)] only supports unit enums",
        ));
    };

    let mut to_id_arms = Vec::new();
    let mut from_id_arms = Vec::new();
    let mut options_items = Vec::new();

    for variant in &data.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(Error::new_spanned(
                variant,
                "#[derive(SettingOption)] variants must be unit variants",
            ));
        }
        let v_ident = &variant.ident;
        let mut id = v_ident.to_string().to_lowercase();
        let mut label = v_ident.to_string();

        for attr in &variant.attrs {
            if !attr.path().is_ident("option") {
                continue;
            }
            attr.parse_args_with(|stream: ParseStream<'_>| {
                while !stream.is_empty() {
                    let key: Ident = stream.parse()?;
                    let _eq: Token![=] = stream.parse()?;
                    match key.to_string().as_str() {
                        "id" => id = stream.parse::<LitStr>()?.value(),
                        "label" => label = stream.parse::<LitStr>()?.value(),
                        other => {
                            return Err(Error::new(
                                key.span(),
                                format!("unknown #[option] key `{other}`"),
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

        to_id_arms.push(quote! { Self::#v_ident => #id });
        from_id_arms.push(quote! { #id => ::std::option::Option::Some(Self::#v_ident) });
        options_items.push(quote! { (#id, #label) });
    }

    Ok(quote! {
        impl ::freshgram::SettingOption for #enum_ident {
            fn option_id(&self) -> &'static str {
                match self {
                    #(#to_id_arms),*
                }
            }

            fn from_option_id(id: &str) -> ::std::option::Option<Self> {
                match id {
                    #(#from_id_arms,)*
                    _ => ::std::option::Option::None,
                }
            }

            fn options() -> &'static [(&'static str, &'static str)] {
                &[#(#options_items),*]
            }
        }
    })
}
