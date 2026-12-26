//! Procedural macros for declarative freshGram Rust plugins.

use proc_macro::TokenStream;

mod dialog;
mod plugin;
mod settings;
mod storage;

/// Exports a freshGram plugin from an `impl` block and routes typed event handlers.
///
/// Optional metadata overrides may be passed as attribute arguments:
/// `#[freshgram::plugin(id = "...", name = "...", settings = config)]`.
#[proc_macro_attribute]
pub fn plugin(attr: TokenStream, item: TokenStream) -> TokenStream {
    plugin::expand(attr.into(), item.into()).into()
}

/// Derives `freshgram::SettingsSchema` for a plugin settings struct.
#[proc_macro_derive(Settings, attributes(settings, setting))]
pub fn derive_settings(input: TokenStream) -> TokenStream {
    settings::expand_settings(input.into()).into()
}

/// Derives `freshgram::SettingOption` for an enum used in a `select` setting.
#[proc_macro_derive(SettingOption, attributes(option))]
pub fn derive_setting_option(input: TokenStream) -> TokenStream {
    settings::expand_setting_option(input.into()).into()
}

/// Derives typed storage slot accessors for a plugin storage schema struct.
#[proc_macro_derive(Storage, attributes(key))]
pub fn derive_storage(input: TokenStream) -> TokenStream {
    storage::expand(input.into()).into()
}

/// Derives `freshgram::DialogSchema` for a declarative UI dialog or window struct.
#[proc_macro_derive(Dialog, attributes(dialog, ui))]
pub fn derive_dialog(input: TokenStream) -> TokenStream {
    dialog::expand(input.into()).into()
}
