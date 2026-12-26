use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_json::{Map as JsonMap, Value as JsonValue, json};
use syn::parse::{Parse, ParseStream};
use syn::{
    Attribute, Error, Expr, ExprArray, ExprLit, FnArg, Ident, ImplItem, ImplItemFn, ItemImpl, Lit,
    LitBool, LitInt, LitStr, Meta, Result, Token, Type,
};

#[derive(Default)]
struct PluginArgs {
    id: Option<String>,
    name: Option<String>,
    description: Option<String>,
    author: Option<String>,
    license: Option<String>,
    settings_field: Option<Ident>,
}

impl Parse for PluginArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let _eq: Token![=] = input.parse()?;
            match key.to_string().as_str() {
                "id" => args.id = Some(input.parse::<LitStr>()?.value()),
                "name" => args.name = Some(input.parse::<LitStr>()?.value()),
                "description" => args.description = Some(input.parse::<LitStr>()?.value()),
                "author" => args.author = Some(input.parse::<LitStr>()?.value()),
                "license" => args.license = Some(input.parse::<LitStr>()?.value()),
                "settings" => args.settings_field = Some(input.parse::<Ident>()?),
                other => {
                    return Err(Error::new(
                        key.span(),
                        format!("unknown #[freshgram::plugin] option `{other}`"),
                    ));
                }
            }
            if input.peek(Token![,]) {
                let _comma: Token![,] = input.parse()?;
            }
        }
        Ok(args)
    }
}

enum HandlerKind {
    Init,
    Event {
        pattern: String,
        filter_key: Option<(String, String)>,
        filter_key2: Option<(String, String)>,
        exclude_types: Vec<String>,
    },
    Outgoing {
        priority: i32,
        media: bool,
        block: bool,
        final_hook: bool,
    },
    Incoming {
        mode: String,
        priority: i32,
        service: bool,
        block: bool,
    },
    Translate {
        name: Option<String>,
        languages: Vec<String>,
        max_chars: Option<i32>,
        markdown: bool,
    },
    Ai {
        name: Option<String>,
        max_chars: Option<i32>,
        markdown: bool,
    },
    Transcribe {
        name: Option<String>,
        max_seconds: Option<i32>,
    },
    SettingsChange,
}

#[derive(Default)]
struct MenuSpec {
    id: String,
    surface: String,
    title: String,
    icon: Option<String>,
    priority: Option<i32>,
    when: JsonMap<String, JsonValue>,
}

struct CommandSpec {
    name: String,
    description: String,
}

struct LinkSpec {
    path: String,
    description: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReceiverKind {
    None,
    Ref,
    MutRef,
}

struct ParsedHandler {
    method: Ident,
    kind: HandlerKind,
    is_async: bool,
    receiver: ReceiverKind,
    has_ctx: bool,
    event_ty: Option<Type>,
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> TokenStream {
    match expand_inner(attr, item) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

fn expand_inner(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let plugin_args: PluginArgs = syn::parse2(attr)?;
    let mut item_impl: ItemImpl = syn::parse2(item)?;
    let self_ty = (*item_impl.self_ty).clone();

    let mut handlers = Vec::new();
    let mut contributed_events = Vec::<String>::new();
    let mut contributed_commands = Vec::<CommandSpec>::new();
    let mut contributed_menus = Vec::<MenuSpec>::new();
    let mut contributed_links = Vec::<LinkSpec>::new();
    let mut has_settings_open = plugin_args.settings_field.is_some();

    for impl_item in &mut item_impl.items {
        let ImplItem::Fn(func) = impl_item else {
            continue;
        };
        let mut kept_attrs = Vec::new();
        for attr in std::mem::take(&mut func.attrs) {
            if let Some(parsed) = parse_handler_attr(
                &attr,
                func,
                &mut contributed_events,
                &mut contributed_commands,
                &mut contributed_menus,
                &mut contributed_links,
                &mut has_settings_open,
            )? {
                handlers.push(parsed);
            } else {
                kept_attrs.push(attr);
            }
        }
        func.attrs = kept_attrs;
    }

    let mut init_stmts = Vec::new();
    let mut event_arms = Vec::new();
    let mut settings_change_call = None;

    if let Some(ref settings_field) = plugin_args.settings_field {
        init_stmts.push(quote! {
            if let ::std::result::Result::Ok(__loaded) =
                ::freshgram::SettingsSchema::load(&__ctx)
            {
                __plugin.#settings_field = __loaded;
            }
        });
    }

    for handler in &handlers {
        if matches!(handler.kind, HandlerKind::SettingsChange) {
            let call = build_invocation(handler, &self_ty, quote! { __ev }, false);
            settings_change_call = Some(call);
            continue;
        }
        match &handler.kind {
            HandlerKind::Init => {
                let call = build_invocation(handler, &self_ty, quote! { __raw }, true);
                init_stmts.push(quote! {
                    let __code = { #call };
                    if __code != 0 {
                        return __code;
                    }
                });
            }
            HandlerKind::Event {
                pattern,
                filter_key,
                filter_key2,
                exclude_types,
            } => {
                let mut cond =
                    quote! { ::freshgram::__private::matches_pattern(#pattern, __ev_type) };
                for excluded in exclude_types {
                    cond = quote! { #cond && __ev_type != #excluded };
                }
                if let Some((k, v)) = filter_key {
                    cond = quote! {
                        #cond && __raw.get(#k).and_then(::freshgram::Value::as_str) == ::std::option::Option::Some(#v)
                    };
                }
                if let Some((k, v)) = filter_key2 {
                    cond = quote! {
                        #cond && __raw.get(#k).and_then(::freshgram::Value::as_str) == ::std::option::Option::Some(#v)
                    };
                }
                let call = build_invocation(handler, &self_ty, quote! { __raw }, true);
                event_arms.push(quote! {
                    if #cond {
                        let __code = { #call };
                        if __code != 0 {
                            __status = __code;
                        }
                    }
                });
            }
            HandlerKind::Outgoing { .. } => {
                let call = build_action_invocation(handler, &self_ty, true);
                event_arms.push(quote! {
                    if __ev_type == "message.outgoing" {
                        let __code = { #call };
                        if __code != 0 {
                            __status = __code;
                        }
                    }
                });
            }
            HandlerKind::Incoming { .. } => {
                let call = build_action_invocation(handler, &self_ty, false);
                event_arms.push(quote! {
                    if __ev_type == "message.incoming" {
                        let __code = { #call };
                        if __code != 0 {
                            __status = __code;
                        }
                    }
                });
            }
            HandlerKind::Translate { markdown, .. } => {
                let call = build_provider_invocation(
                    handler,
                    &self_ty,
                    ProviderKind::Translate {
                        markdown: *markdown,
                    },
                );
                event_arms.push(quote! {
                    if __ev_type == "translate.request" {
                        #call
                    }
                });
            }
            HandlerKind::Ai { markdown, .. } => {
                let call = build_provider_invocation(
                    handler,
                    &self_ty,
                    ProviderKind::Ai {
                        markdown: *markdown,
                    },
                );
                event_arms.push(quote! {
                    if __ev_type == "ai.request" {
                        #call
                    }
                });
            }
            HandlerKind::Transcribe { .. } => {
                let call = build_provider_invocation(handler, &self_ty, ProviderKind::Transcribe);
                event_arms.push(quote! {
                    if __ev_type == "transcribe.request" {
                        #call
                    }
                });
            }
            HandlerKind::SettingsChange => {}
        }
    }

    let auto_settings_arms = if let Some(ref settings_field) = plugin_args.settings_field {
        let on_change = settings_change_call.unwrap_or_else(|| quote! { 0 });
        let open_arm = if has_settings_open {
            quote! {}
        } else {
            quote! {
                if __ev_type == "settings.open" {
                    let __page = ::freshgram::SettingsSchema::to_page(&__plugin.#settings_field);
                    if let ::std::result::Result::Err(__err) = __ctx.ui().settings_page(&__page) {
                        let _ = __ctx.log(&::std::format!("settings_page error: {__err}"));
                    }
                } else
            }
        };
        quote! {
            #open_arm
            if __ev_type.starts_with("settings.")
                && __ev_type != "settings.open"
                && __ev_type != "settings.long_click"
            {
                if let ::std::result::Result::Ok(__ev) =
                    ::freshgram::cbor::from_value::<::freshgram::events::SettingEvent>(__raw)
                {
                    match ::freshgram::SettingsSchema::apply_event(
                        &mut __plugin.#settings_field,
                        &__ev,
                        &__ctx,
                    ) {
                        ::std::result::Result::Ok(_) => {
                            let _ = { #on_change };
                        }
                        ::std::result::Result::Err(__err) => {
                            let _ = __ctx.log(&::std::format!("settings apply error: {__err}"));
                        }
                    }
                }
            }
        }
    } else if let Some(on_change) = settings_change_call {
        quote! {
            if __ev_type.starts_with("settings.")
                && __ev_type != "settings.open"
                && __ev_type != "settings.long_click"
            {
                if let ::std::result::Result::Ok(__ev) =
                    ::freshgram::cbor::from_value::<::freshgram::events::SettingEvent>(__raw)
                {
                    let _ = { #on_change };
                }
            }
        }
    } else {
        quote! {}
    };

    let section_json = build_contributes_json(
        &plugin_args,
        &handlers,
        &contributed_events,
        &contributed_commands,
        &contributed_menus,
        &contributed_links,
        has_settings_open,
    );
    let section_bytes = section_json.as_bytes();
    let section_len = section_bytes.len();
    let section_lit = proc_macro2::Literal::byte_string(section_bytes);
    let section_ident = format_ident!("__FRESHGRAM_CONTRIBUTES");

    Ok(quote! {
        #item_impl

        #[cfg(target_arch = "wasm32")]
        #[unsafe(link_section = "freshgram.contributes")]
        #[used]
        static #section_ident: [u8; #section_len] = *#section_lit;

        ::std::thread_local! {
            static __FRESHGRAM_INSTANCE: ::std::cell::RefCell<::std::option::Option<#self_ty>> =
                const { ::std::cell::RefCell::new(::std::option::Option::None) };
        }

        fn __freshgram_handle_init(__raw: &::freshgram::Value) -> i32 {
            __FRESHGRAM_INSTANCE.with(|__cell| {
                let mut __slot = __cell.borrow_mut();
                let __plugin = __slot.get_or_insert_with(<#self_ty as ::std::default::Default>::default);
                let __ctx = ::freshgram::Context::new();
                #(#init_stmts)*
                0
            })
        }

        fn __freshgram_handle_event(__raw: &::freshgram::Value) -> i32 {
            let __ev_type = __raw
                .get("type")
                .and_then(::freshgram::Value::as_str)
                .unwrap_or("");
            if __ev_type == "call.result" {
                ::freshgram::__private::resolve_ticket(__raw);
                ::freshgram::__private::poll_ready();
                return 0;
            }
            let __code = __FRESHGRAM_INSTANCE.with(|__cell| {
                let mut __slot = __cell.borrow_mut();
                let __plugin = __slot.get_or_insert_with(<#self_ty as ::std::default::Default>::default);
                let __ctx = ::freshgram::Context::new();
                let mut __status = 0i32;
                #auto_settings_arms
                #(#event_arms)*
                __status
            });
            ::freshgram::__private::poll_ready();
            __code
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn fg_alloc(size: u32) -> u32 {
            ::freshgram::__private::alloc(size)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn fg_free(pointer: u32, size: u32) {
            ::freshgram::__private::free(pointer, size)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn fg_init(pointer: u32, size: u32) -> i32 {
            ::freshgram::__private::install_panic_hook();
            let __code = ::freshgram::__private::dispatch(pointer, size, __freshgram_handle_init);
            ::freshgram::__private::poll_ready();
            __code
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn fg_on_event(pointer: u32, size: u32) -> i32 {
            ::freshgram::__private::dispatch(pointer, size, __freshgram_handle_event)
        }
    })
}

fn build_invocation(
    handler: &ParsedHandler,
    self_ty: &Type,
    raw_expr: TokenStream,
    decode_from_value: bool,
) -> TokenStream {
    let method = &handler.method;
    let ev_binding = match (&handler.event_ty, decode_from_value) {
        (Some(ty), true) => quote! {
            let __arg_ev: #ty = match ::freshgram::cbor::from_value(#raw_expr) {
                ::std::result::Result::Ok(__v) => __v,
                ::std::result::Result::Err(__err) => {
                    let _ = __ctx.log(&::std::format!("event decode error: {__err}"));
                    return -1;
                }
            };
        },
        (Some(_), false) => quote! {
            let __arg_ev = #raw_expr;
        },
        (None, _) => quote! {},
    };

    let mut args = Vec::new();
    if handler.has_ctx {
        args.push(quote! { &__ctx });
    }
    if handler.event_ty.is_some() {
        args.push(quote! { __arg_ev });
    }

    if handler.is_async {
        let spawn_body = match handler.receiver {
            ReceiverKind::None => quote! {
                ::freshgram::spawn(async move {
                    let __ctx = ::freshgram::Context::new();
                    let __res = <#self_ty>::#method(#(#args),*).await;
                    let _ = ::freshgram::__private::HandlerReturn::into_status(__res);
                });
            },
            ReceiverKind::Ref => quote! {
                let __cloned = ::std::clone::Clone::clone(__plugin);
                ::freshgram::spawn(async move {
                    let __ctx = ::freshgram::Context::new();
                    let __res = __cloned.#method(#(#args),*).await;
                    let _ = ::freshgram::__private::HandlerReturn::into_status(__res);
                });
            },
            ReceiverKind::MutRef => quote! {
                let mut __cloned = ::std::clone::Clone::clone(__plugin);
                ::freshgram::spawn(async move {
                    let __ctx = ::freshgram::Context::new();
                    let __res = __cloned.#method(#(#args),*).await;
                    let _ = ::freshgram::__private::HandlerReturn::into_status(__res);
                });
            },
        };
        quote! {
            #ev_binding
            #spawn_body
            0i32
        }
    } else {
        let call_expr = match handler.receiver {
            ReceiverKind::None => quote! { <#self_ty>::#method(#(#args),*) },
            ReceiverKind::Ref | ReceiverKind::MutRef => quote! { __plugin.#method(#(#args),*) },
        };
        quote! {
            #ev_binding
            ::freshgram::__private::HandlerReturn::into_status(#call_expr)
        }
    }
}

fn build_action_invocation(handler: &ParsedHandler, self_ty: &Type, outgoing: bool) -> TokenStream {
    let method = &handler.method;
    let ev_ty = if outgoing {
        quote! { ::freshgram::events::OutgoingEvent }
    } else {
        quote! { ::freshgram::events::IncomingEvent }
    };
    let apply_fn = if outgoing {
        quote! { ::freshgram::__private::apply_outgoing_action }
    } else {
        quote! { ::freshgram::__private::apply_incoming_action }
    };
    let mut args = Vec::new();
    if handler.has_ctx {
        args.push(quote! { &__ctx });
    }
    if handler.event_ty.is_some() {
        args.push(quote! { __arg_ev });
    }
    let call_expr = match handler.receiver {
        ReceiverKind::None => quote! { <#self_ty>::#method(#(#args),*) },
        ReceiverKind::Ref | ReceiverKind::MutRef => quote! { __plugin.#method(#(#args),*) },
    };
    quote! {
        let __arg_ev: #ev_ty = match ::freshgram::cbor::from_value(__raw) {
            ::std::result::Result::Ok(__v) => __v,
            ::std::result::Result::Err(__err) => {
                let _ = __ctx.log(&::std::format!("hook decode error: {__err}"));
                return -1;
            }
        };
        match #call_expr {
            ::std::result::Result::Ok(__action) => #apply_fn(&__ctx, __action),
            ::std::result::Result::Err(__err) => {
                let _ = __ctx.log(&::std::format!("hook error: {__err}"));
                -1
            }
        }
    }
}

enum ProviderKind {
    Translate { markdown: bool },
    Ai { markdown: bool },
    Transcribe,
}

fn build_provider_invocation(
    handler: &ParsedHandler,
    self_ty: &Type,
    provider: ProviderKind,
) -> TokenStream {
    let method = &handler.method;
    let (req_ty, reply_fn) = match provider {
        ProviderKind::Translate { markdown } => (
            quote! { ::freshgram::events::TranslateRequest },
            quote! { ::freshgram::__private::finish_translate(__ticket, __res, #markdown) },
        ),
        ProviderKind::Ai { markdown } => (
            quote! { ::freshgram::events::AiRequest },
            quote! { ::freshgram::__private::finish_ai(__ticket, __res, #markdown) },
        ),
        ProviderKind::Transcribe => (
            quote! { ::freshgram::events::TranscribeRequest },
            quote! { ::freshgram::__private::finish_transcribe(__ticket, __res) },
        ),
    };
    let mut args = Vec::new();
    if handler.has_ctx {
        args.push(quote! { &__ctx });
    }
    if handler.event_ty.is_some() {
        args.push(quote! { __req });
    }

    if handler.is_async {
        let call = match handler.receiver {
            ReceiverKind::None => quote! {
                ::freshgram::spawn(async move {
                    let __ctx = ::freshgram::Context::new();
                    let __res = <#self_ty>::#method(#(#args),*).await;
                    #reply_fn;
                });
            },
            ReceiverKind::Ref => quote! {
                let __cloned = ::std::clone::Clone::clone(__plugin);
                ::freshgram::spawn(async move {
                    let __ctx = ::freshgram::Context::new();
                    let __res = __cloned.#method(#(#args),*).await;
                    #reply_fn;
                });
            },
            ReceiverKind::MutRef => quote! {
                let mut __cloned = ::std::clone::Clone::clone(__plugin);
                ::freshgram::spawn(async move {
                    let __ctx = ::freshgram::Context::new();
                    let __res = __cloned.#method(#(#args),*).await;
                    #reply_fn;
                });
            },
        };
        quote! {
            if let ::std::result::Result::Ok(__req) = ::freshgram::cbor::from_value::<#req_ty>(__raw) {
                let __ticket = __req.ticket;
                #call
            }
        }
    } else {
        let call = match handler.receiver {
            ReceiverKind::None => quote! { <#self_ty>::#method(#(#args),*) },
            ReceiverKind::Ref | ReceiverKind::MutRef => quote! { __plugin.#method(#(#args),*) },
        };
        quote! {
            if let ::std::result::Result::Ok(__req) = ::freshgram::cbor::from_value::<#req_ty>(__raw) {
                let __ticket = __req.ticket;
                let __res = #call;
                #reply_fn;
            }
        }
    }
}

fn inspect_signature(func: &ImplItemFn) -> Result<(ReceiverKind, bool, Option<Type>)> {
    let mut receiver = ReceiverKind::None;
    let mut params = Vec::new();
    for input in &func.sig.inputs {
        match input {
            FnArg::Receiver(r) => {
                receiver = if r.mutability.is_some() {
                    ReceiverKind::MutRef
                } else {
                    ReceiverKind::Ref
                };
            }
            FnArg::Typed(pat_type) => {
                params.push((*pat_type.ty).clone());
            }
        }
    }
    match params.len() {
        0 => Ok((receiver, false, None)),
        1 => {
            if is_context_type(&params[0]) {
                Ok((receiver, true, None))
            } else {
                Ok((receiver, false, Some(params.remove(0))))
            }
        }
        2 => Ok((receiver, true, Some(params.remove(1)))),
        _ => Err(Error::new_spanned(
            &func.sig,
            "freshgram handler expects at most (&self, &Context, Event)",
        )),
    }
}

fn is_context_type(ty: &Type) -> bool {
    match ty {
        Type::Reference(r) => is_context_type(&r.elem),
        Type::Path(p) => p
            .path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "Context"),
        _ => false,
    }
}

fn parse_handler_attr(
    attr: &Attribute,
    func: &ImplItemFn,
    events: &mut Vec<String>,
    commands: &mut Vec<CommandSpec>,
    menus: &mut Vec<MenuSpec>,
    links: &mut Vec<LinkSpec>,
    has_settings_open: &mut bool,
) -> Result<Option<ParsedHandler>> {
    let Some(ident) = attr.path().get_ident() else {
        return Ok(None);
    };
    let name = ident.to_string();
    let is_handler = matches!(
        name.as_str(),
        "on_init"
            | "on"
            | "on_message"
            | "on_message_edit"
            | "on_message_delete"
            | "on_pinned"
            | "on_command"
            | "on_menu"
            | "on_outgoing"
            | "on_incoming"
            | "on_setting"
            | "on_settings_open"
            | "on_settings_change"
            | "on_dialog"
            | "on_window"
            | "on_long_click"
            | "on_timer"
            | "on_badge_click"
            | "on_link"
            | "on_plugin_message"
            | "on_toast"
            | "on_toast_close"
            | "on_translate"
            | "on_ai"
            | "on_transcribe"
            | "on_chat_opened"
            | "on_typing"
            | "on_read"
            | "on_member"
            | "on_title_changed"
            | "on_story"
            | "on_call"
            | "on_user_status"
            | "on_media_progress"
            | "on_app_focus"
            | "on_app_blur"
            | "on_app_activity"
    );
    if !is_handler {
        return Ok(None);
    }

    let (receiver, has_ctx, event_ty) = inspect_signature(func)?;
    let is_async = func.sig.asyncness.is_some();
    let method = func.sig.ident.clone();

    let kind = match name.as_str() {
        "on_init" => HandlerKind::Init,
        "on_settings_change" => HandlerKind::SettingsChange,
        "on_settings_open" => {
            *has_settings_open = true;
            HandlerKind::Event {
                pattern: "settings.open".to_string(),
                filter_key: None,
                filter_key2: None,
                exclude_types: Vec::new(),
            }
        }
        "on_message" => {
            push_unique(events, "message.new");
            simple_event("message.new")
        }
        "on_message_edit" => {
            push_unique(events, "message.edit");
            simple_event("message.edit")
        }
        "on_message_delete" => {
            push_unique(events, "message.delete");
            simple_event("message.delete")
        }
        "on_pinned" => {
            push_unique(events, "message.pinned");
            simple_event("message.pinned")
        }
        "on_chat_opened" => {
            push_unique(events, "chat.opened");
            simple_event("chat.opened")
        }
        "on_typing" => {
            push_unique(events, "chat.typing");
            simple_event("chat.typing")
        }
        "on_read" => {
            push_unique(events, "chat.read");
            simple_event("chat.read")
        }
        "on_member" => {
            push_unique(events, "chat.member");
            simple_event("chat.member")
        }
        "on_title_changed" => {
            push_unique(events, "chat.title_changed");
            simple_event("chat.title_changed")
        }
        "on_story" => {
            push_unique(events, "story.new");
            simple_event("story.new")
        }
        "on_call" => {
            push_unique(events, "call.incoming");
            push_unique(events, "call.ended");
            simple_event("call.*")
        }
        "on_user_status" => {
            push_unique(events, "user.status");
            simple_event("user.status")
        }
        "on_media_progress" => simple_event("media.progress"),
        "on_app_focus" => {
            push_unique(events, "app.focus");
            simple_event("app.focus")
        }
        "on_app_blur" => {
            push_unique(events, "app.blur");
            simple_event("app.blur")
        }
        "on_app_activity" => {
            push_unique(events, "app.activity");
            simple_event("app.activity")
        }
        "on" => {
            let pattern: LitStr = attr.parse_args()?;
            let value = pattern.value();
            if !value.ends_with('*') {
                push_unique(events, &value);
            }
            simple_event(&value)
        }
        "on_command" => {
            let (cmd_name, description) = parse_str_and_opt_kv(attr, "description")?;
            commands.push(CommandSpec {
                name: cmd_name.clone(),
                description: description.unwrap_or_default(),
            });
            HandlerKind::Event {
                pattern: "command".to_string(),
                filter_key: Some(("name".to_string(), cmd_name)),
                filter_key2: None,
                exclude_types: Vec::new(),
            }
        }
        "on_menu" => {
            let spec = parse_menu_attr(attr)?;
            let filter_key = Some(("id".to_string(), spec.id.clone()));
            let filter_key2 = if spec.surface.is_empty() {
                None
            } else {
                Some(("surface".to_string(), spec.surface.clone()))
            };
            menus.push(spec);
            HandlerKind::Event {
                pattern: "menu.click".to_string(),
                filter_key,
                filter_key2,
                exclude_types: Vec::new(),
            }
        }
        "on_setting" => {
            let item_id = parse_optional_str(attr)?;
            HandlerKind::Event {
                pattern: "settings.*".to_string(),
                filter_key: item_id.map(|id| ("id".to_string(), id)),
                filter_key2: None,
                exclude_types: vec![
                    "settings.open".to_string(),
                    "settings.long_click".to_string(),
                ],
            }
        }
        "on_dialog" => {
            let item_id = parse_optional_str(attr)?;
            HandlerKind::Event {
                pattern: "dialog.*".to_string(),
                filter_key: item_id.map(|id| ("id".to_string(), id)),
                filter_key2: None,
                exclude_types: vec!["dialog.long_click".to_string()],
            }
        }
        "on_window" => {
            let (win_id, item_id) = parse_str_and_opt_kv(attr, "item")?;
            HandlerKind::Event {
                pattern: "window.*".to_string(),
                filter_key: Some(("window".to_string(), win_id)),
                filter_key2: item_id.map(|id| ("id".to_string(), id)),
                exclude_types: vec!["window.long_click".to_string()],
            }
        }
        "on_long_click" => {
            let kvs = parse_kv_map(attr)?;
            let filter_key = kvs.get("item").cloned().map(|id| ("id".to_string(), id));
            let filter_key2 = kvs
                .get("window")
                .cloned()
                .map(|w| ("window".to_string(), w));
            HandlerKind::Event {
                pattern: "*.long_click".to_string(),
                filter_key,
                filter_key2,
                exclude_types: Vec::new(),
            }
        }
        "on_timer" => {
            let timer_id = parse_optional_str(attr)?;
            HandlerKind::Event {
                pattern: "timer".to_string(),
                filter_key: timer_id.map(|id| ("id".to_string(), id)),
                filter_key2: None,
                exclude_types: Vec::new(),
            }
        }
        "on_badge_click" => {
            let badge_id = parse_optional_str(attr)?;
            HandlerKind::Event {
                pattern: "badge.click".to_string(),
                filter_key: badge_id.map(|id| ("id".to_string(), id)),
                filter_key2: None,
                exclude_types: Vec::new(),
            }
        }
        "on_link" => {
            let (path, description) = parse_opt_str_and_kv(attr, "description")?;
            if let Some(ref link_path) = path {
                links.push(LinkSpec {
                    path: link_path.clone(),
                    description: description.unwrap_or_default(),
                });
            }
            HandlerKind::Event {
                pattern: "link.open".to_string(),
                filter_key: path.map(|p| ("path".to_string(), p)),
                filter_key2: None,
                exclude_types: Vec::new(),
            }
        }
        "on_plugin_message" => {
            let kvs = parse_kv_map(attr)?;
            let sender = kvs
                .get("from")
                .cloned()
                .or_else(|| parse_optional_str(attr).ok().flatten());
            HandlerKind::Event {
                pattern: "plugin.message".to_string(),
                filter_key: sender.map(|s| ("from".to_string(), s)),
                filter_key2: None,
                exclude_types: Vec::new(),
            }
        }
        "on_toast" => {
            let action_id = parse_optional_str(attr)?;
            HandlerKind::Event {
                pattern: "toast.click".to_string(),
                filter_key: action_id.map(|id| ("id".to_string(), id)),
                filter_key2: None,
                exclude_types: Vec::new(),
            }
        }
        "on_toast_close" => {
            let action_id = parse_optional_str(attr)?;
            HandlerKind::Event {
                pattern: "toast.close".to_string(),
                filter_key: action_id.map(|id| ("id".to_string(), id)),
                filter_key2: None,
                exclude_types: Vec::new(),
            }
        }
        "on_outgoing" => parse_outgoing_attr(attr)?,
        "on_incoming" => parse_incoming_attr(attr)?,
        "on_translate" => parse_translate_attr(attr)?,
        "on_ai" => parse_ai_attr(attr)?,
        "on_transcribe" => parse_transcribe_attr(attr)?,
        _ => unreachable!(),
    };

    Ok(Some(ParsedHandler {
        method,
        kind,
        is_async,
        receiver,
        has_ctx,
        event_ty,
    }))
}

fn simple_event(pattern: &str) -> HandlerKind {
    HandlerKind::Event {
        pattern: pattern.to_string(),
        filter_key: None,
        filter_key2: None,
        exclude_types: Vec::new(),
    }
}

fn push_unique(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|existing| existing == item) {
        list.push(item.to_string());
    }
}

fn parse_optional_str(attr: &Attribute) -> Result<Option<String>> {
    match &attr.meta {
        Meta::Path(_) => Ok(None),
        Meta::List(_) => Ok(Some(attr.parse_args::<LitStr>()?.value())),
        Meta::NameValue(_) => Err(Error::new_spanned(attr, "unexpected `=` attribute syntax")),
    }
}

fn parse_str_and_opt_kv(attr: &Attribute, opt_key: &str) -> Result<(String, Option<String>)> {
    attr.parse_args_with(|input: ParseStream<'_>| {
        let first: LitStr = input.parse()?;
        let mut extra = None;
        if input.peek(Token![,]) {
            let _comma: Token![,] = input.parse()?;
            if !input.is_empty() {
                let key: Ident = input.parse()?;
                if key != opt_key {
                    return Err(Error::new(
                        key.span(),
                        format!("expected `{opt_key}`, found `{key}`"),
                    ));
                }
                let _eq: Token![=] = input.parse()?;
                extra = Some(input.parse::<LitStr>()?.value());
            }
        }
        Ok((first.value(), extra))
    })
}

fn parse_opt_str_and_kv(
    attr: &Attribute,
    opt_key: &str,
) -> Result<(Option<String>, Option<String>)> {
    if matches!(attr.meta, Meta::Path(_)) {
        return Ok((None, None));
    }
    let (first, extra) = parse_str_and_opt_kv(attr, opt_key)?;
    Ok((Some(first), extra))
}

fn parse_kv_map(attr: &Attribute) -> Result<std::collections::BTreeMap<String, String>> {
    let mut map = std::collections::BTreeMap::new();
    if matches!(attr.meta, Meta::Path(_)) {
        return Ok(map);
    }
    let _ = attr.parse_args_with(|input: ParseStream<'_>| {
        while !input.is_empty() {
            if input.peek(LitStr) {
                let _lit: LitStr = input.parse()?;
                if input.peek(Token![,]) {
                    let _comma: Token![,] = input.parse()?;
                }
                continue;
            }
            let key: Ident = input.parse()?;
            let _eq: Token![=] = input.parse()?;
            let val: LitStr = input.parse()?;
            map.insert(key.to_string(), val.value());
            if input.peek(Token![,]) {
                let _comma: Token![,] = input.parse()?;
            }
        }
        Ok(())
    });
    Ok(map)
}

fn parse_menu_attr(attr: &Attribute) -> Result<MenuSpec> {
    attr.parse_args_with(|input: ParseStream<'_>| {
        let mut spec = MenuSpec {
            id: input.parse::<LitStr>()?.value(),
            ..MenuSpec::default()
        };
        while input.peek(Token![,]) {
            let _comma: Token![,] = input.parse()?;
            if input.is_empty() {
                break;
            }
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                "surface" => {
                    let _eq: Token![=] = input.parse()?;
                    spec.surface = input.parse::<LitStr>()?.value();
                }
                "title" => {
                    let _eq: Token![=] = input.parse()?;
                    spec.title = input.parse::<LitStr>()?.value();
                }
                "icon" => {
                    let _eq: Token![=] = input.parse()?;
                    spec.icon = Some(input.parse::<LitStr>()?.value());
                }
                "priority" => {
                    let _eq: Token![=] = input.parse()?;
                    spec.priority = Some(input.parse::<LitInt>()?.base10_parse()?);
                }
                "when" => {
                    let content;
                    syn::parenthesized!(content in input);
                    while !content.is_empty() {
                        let wk: Ident = content.parse()?;
                        let _eq: Token![=] = content.parse()?;
                        let expr: Expr = content.parse()?;
                        spec.when.insert(wk.to_string(), expr_to_json(&expr)?);
                        if content.peek(Token![,]) {
                            let _c: Token![,] = content.parse()?;
                        }
                    }
                }
                other => {
                    return Err(Error::new(
                        key.span(),
                        format!("unknown #[on_menu] option `{other}`"),
                    ));
                }
            }
        }
        Ok(spec)
    })
}

fn parse_outgoing_attr(attr: &Attribute) -> Result<HandlerKind> {
    let mut priority = 0;
    let mut media = false;
    let mut block = false;
    let mut final_hook = false;
    if !matches!(attr.meta, Meta::Path(_)) {
        attr.parse_args_with(|input: ParseStream<'_>| {
            while !input.is_empty() {
                let key: Ident = input.parse()?;
                let _eq: Token![=] = input.parse()?;
                match key.to_string().as_str() {
                    "priority" => priority = input.parse::<LitInt>()?.base10_parse()?,
                    "media" => media = input.parse::<LitBool>()?.value(),
                    "block" => block = input.parse::<LitBool>()?.value(),
                    "final_hook" => final_hook = input.parse::<LitBool>()?.value(),
                    other => {
                        return Err(Error::new(
                            key.span(),
                            format!("unknown #[on_outgoing] option `{other}`"),
                        ));
                    }
                }
                if input.peek(Token![,]) {
                    let _c: Token![,] = input.parse()?;
                }
            }
            Ok(())
        })?;
    }
    Ok(HandlerKind::Outgoing {
        priority,
        media,
        block,
        final_hook,
    })
}

fn parse_incoming_attr(attr: &Attribute) -> Result<HandlerKind> {
    let mut mode = "swap".to_string();
    let mut priority = 0;
    let mut service = false;
    let mut block = false;
    if !matches!(attr.meta, Meta::Path(_)) {
        attr.parse_args_with(|input: ParseStream<'_>| {
            while !input.is_empty() {
                let key: Ident = input.parse()?;
                let _eq: Token![=] = input.parse()?;
                match key.to_string().as_str() {
                    "mode" => mode = input.parse::<LitStr>()?.value(),
                    "priority" => priority = input.parse::<LitInt>()?.base10_parse()?,
                    "service" => service = input.parse::<LitBool>()?.value(),
                    "block" => block = input.parse::<LitBool>()?.value(),
                    other => {
                        return Err(Error::new(
                            key.span(),
                            format!("unknown #[on_incoming] option `{other}`"),
                        ));
                    }
                }
                if input.peek(Token![,]) {
                    let _c: Token![,] = input.parse()?;
                }
            }
            Ok(())
        })?;
    }
    Ok(HandlerKind::Incoming {
        mode,
        priority,
        service,
        block,
    })
}

fn parse_translate_attr(attr: &Attribute) -> Result<HandlerKind> {
    let mut name = None;
    let mut languages = Vec::new();
    let mut max_chars = None;
    let mut markdown = false;
    if !matches!(attr.meta, Meta::Path(_)) {
        attr.parse_args_with(|input: ParseStream<'_>| {
            while !input.is_empty() {
                let key: Ident = input.parse()?;
                let _eq: Token![=] = input.parse()?;
                match key.to_string().as_str() {
                    "name" => name = Some(input.parse::<LitStr>()?.value()),
                    "languages" => {
                        let arr: ExprArray = input.parse()?;
                        for elem in arr.elems {
                            if let Expr::Lit(ExprLit {
                                lit: Lit::Str(s), ..
                            }) = elem
                            {
                                languages.push(s.value());
                            } else {
                                return Err(Error::new_spanned(
                                    elem,
                                    "expected language string literal",
                                ));
                            }
                        }
                    }
                    "max_chars" => max_chars = Some(input.parse::<LitInt>()?.base10_parse()?),
                    "markdown" => markdown = input.parse::<LitBool>()?.value(),
                    other => {
                        return Err(Error::new(
                            key.span(),
                            format!("unknown #[on_translate] option `{other}`"),
                        ));
                    }
                }
                if input.peek(Token![,]) {
                    let _c: Token![,] = input.parse()?;
                }
            }
            Ok(())
        })?;
    }
    Ok(HandlerKind::Translate {
        name,
        languages,
        max_chars,
        markdown,
    })
}

fn parse_ai_attr(attr: &Attribute) -> Result<HandlerKind> {
    let mut name = None;
    let mut max_chars = None;
    let mut markdown = false;
    if !matches!(attr.meta, Meta::Path(_)) {
        attr.parse_args_with(|input: ParseStream<'_>| {
            while !input.is_empty() {
                let key: Ident = input.parse()?;
                let _eq: Token![=] = input.parse()?;
                match key.to_string().as_str() {
                    "name" => name = Some(input.parse::<LitStr>()?.value()),
                    "max_chars" => max_chars = Some(input.parse::<LitInt>()?.base10_parse()?),
                    "markdown" => markdown = input.parse::<LitBool>()?.value(),
                    other => {
                        return Err(Error::new(
                            key.span(),
                            format!("unknown #[on_ai] option `{other}`"),
                        ));
                    }
                }
                if input.peek(Token![,]) {
                    let _c: Token![,] = input.parse()?;
                }
            }
            Ok(())
        })?;
    }
    Ok(HandlerKind::Ai {
        name,
        max_chars,
        markdown,
    })
}

fn parse_transcribe_attr(attr: &Attribute) -> Result<HandlerKind> {
    let mut name = None;
    let mut max_seconds = None;
    if !matches!(attr.meta, Meta::Path(_)) {
        attr.parse_args_with(|input: ParseStream<'_>| {
            while !input.is_empty() {
                let key: Ident = input.parse()?;
                let _eq: Token![=] = input.parse()?;
                match key.to_string().as_str() {
                    "name" => name = Some(input.parse::<LitStr>()?.value()),
                    "max_seconds" => max_seconds = Some(input.parse::<LitInt>()?.base10_parse()?),
                    other => {
                        return Err(Error::new(
                            key.span(),
                            format!("unknown #[on_transcribe] option `{other}`"),
                        ));
                    }
                }
                if input.peek(Token![,]) {
                    let _c: Token![,] = input.parse()?;
                }
            }
            Ok(())
        })?;
    }
    Ok(HandlerKind::Transcribe { name, max_seconds })
}

fn expr_to_json(expr: &Expr) -> Result<JsonValue> {
    match expr {
        Expr::Lit(ExprLit { lit, .. }) => match lit {
            Lit::Bool(b) => Ok(JsonValue::Bool(b.value())),
            Lit::Str(s) => Ok(JsonValue::String(s.value())),
            Lit::Int(i) => Ok(JsonValue::Number(i.base10_parse::<i64>()?.into())),
            _ => Err(Error::new_spanned(expr, "unsupported literal in attribute")),
        },
        Expr::Array(arr) => {
            let mut items = Vec::new();
            for elem in &arr.elems {
                items.push(expr_to_json(elem)?);
            }
            Ok(JsonValue::Array(items))
        }
        _ => Err(Error::new_spanned(
            expr,
            "unsupported expression in attribute",
        )),
    }
}

fn build_contributes_json(
    args: &PluginArgs,
    handlers: &[ParsedHandler],
    events: &[String],
    commands: &[CommandSpec],
    menus: &[MenuSpec],
    links: &[LinkSpec],
    has_settings_open: bool,
) -> String {
    let mut root = JsonMap::new();
    let mut overrides = JsonMap::new();
    if let Some(ref id) = args.id {
        overrides.insert("id".to_string(), json!(id));
    }
    if let Some(ref name) = args.name {
        overrides.insert("name".to_string(), json!(name));
    }
    if let Some(ref desc) = args.description {
        overrides.insert("description".to_string(), json!(desc));
    }
    if let Some(ref author) = args.author {
        overrides.insert("author".to_string(), json!({ "name": author }));
    }
    if let Some(ref license) = args.license {
        overrides.insert("license".to_string(), json!(license));
    }
    if !overrides.is_empty() {
        root.insert("meta".to_string(), JsonValue::Object(overrides));
    }

    let mut contributes = JsonMap::new();
    if !events.is_empty() {
        contributes.insert("events".to_string(), json!(events));
    }
    if !commands.is_empty() {
        let list: Vec<JsonValue> = commands
            .iter()
            .map(|c| json!({ "name": c.name, "description": c.description }))
            .collect();
        contributes.insert("commands".to_string(), JsonValue::Array(list));
    }
    if !menus.is_empty() {
        let list: Vec<JsonValue> = menus
            .iter()
            .map(|m| {
                let mut obj = JsonMap::new();
                obj.insert("id".to_string(), json!(m.id));
                if !m.surface.is_empty() {
                    obj.insert("surface".to_string(), json!(m.surface));
                }
                if !m.title.is_empty() {
                    obj.insert("title".to_string(), json!(m.title));
                }
                if let Some(ref icon) = m.icon {
                    obj.insert("icon".to_string(), json!(icon));
                }
                if let Some(priority) = m.priority {
                    obj.insert("priority".to_string(), json!(priority));
                }
                if !m.when.is_empty() {
                    obj.insert("when".to_string(), JsonValue::Object(m.when.clone()));
                }
                JsonValue::Object(obj)
            })
            .collect();
        contributes.insert("menus".to_string(), JsonValue::Array(list));
    }
    if !links.is_empty() {
        let list: Vec<JsonValue> = links
            .iter()
            .map(|l| json!({ "path": l.path, "description": l.description }))
            .collect();
        contributes.insert("links".to_string(), JsonValue::Array(list));
    }
    if has_settings_open {
        contributes.insert("settingsPage".to_string(), json!(true));
    }

    for handler in handlers {
        match &handler.kind {
            HandlerKind::Outgoing {
                priority,
                media,
                block,
                final_hook,
            } => {
                contributes.insert(
                    "outgoing".to_string(),
                    json!({
                        "priority": priority,
                        "media": media,
                        "onFailure": if *block { "block" } else { "continue" },
                        "final": final_hook,
                    }),
                );
            }
            HandlerKind::Incoming {
                mode,
                priority,
                service,
                block,
            } => {
                contributes.insert(
                    "incoming".to_string(),
                    json!({
                        "mode": mode,
                        "priority": priority,
                        "service": service,
                        "onFailure": if *block { "block" } else { "continue" },
                    }),
                );
            }
            HandlerKind::Translate {
                name,
                languages,
                max_chars,
                ..
            } => {
                let mut obj = JsonMap::new();
                if let Some(n) = name {
                    obj.insert("name".to_string(), json!(n));
                }
                if !languages.is_empty() {
                    obj.insert("languages".to_string(), json!(languages));
                }
                if let Some(mc) = max_chars {
                    obj.insert("maxChars".to_string(), json!(mc));
                }
                contributes.insert("translator".to_string(), JsonValue::Object(obj));
            }
            HandlerKind::Ai {
                name, max_chars, ..
            } => {
                let mut obj = JsonMap::new();
                if let Some(n) = name {
                    obj.insert("name".to_string(), json!(n));
                }
                if let Some(mc) = max_chars {
                    obj.insert("maxChars".to_string(), json!(mc));
                }
                contributes.insert("aiProvider".to_string(), JsonValue::Object(obj));
            }
            HandlerKind::Transcribe {
                name, max_seconds, ..
            } => {
                let mut obj = JsonMap::new();
                if let Some(n) = name {
                    obj.insert("name".to_string(), json!(n));
                }
                if let Some(ms) = max_seconds {
                    obj.insert("maxSeconds".to_string(), json!(ms));
                }
                contributes.insert("transcriber".to_string(), JsonValue::Object(obj));
            }
            _ => {}
        }
    }

    root.insert("contributes".to_string(), JsonValue::Object(contributes));
    JsonValue::Object(root).to_string()
}
