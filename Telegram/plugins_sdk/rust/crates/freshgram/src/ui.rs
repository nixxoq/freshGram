//! Declarative UI tree builders and schema traits for settings, dialogs, and windows.

use crate::cbor::Value;
use crate::context::Context;
use crate::error::Result;
use crate::events::SettingEvent;

/// Visual style of a button in a dialog, window, or settings page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "fixed set of host UI button styles"
)]
pub enum ButtonStyle {
    /// Standard neutral button.
    #[default]
    Default,
    /// Accent primary action button.
    Primary,
    /// Destructive red action button.
    Danger,
}

impl ButtonStyle {
    fn as_wire(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Primary => Some("primary"),
            Self::Danger => Some("danger"),
        }
    }
}

/// Display mode of a plugin window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "two host window presentation modes"
)]
pub enum WindowMode {
    /// Modal layer over the active Telegram window.
    #[default]
    Layer,
    /// Separate top-level window.
    Window,
}

impl WindowMode {
    pub(crate) fn as_wire(self) -> &'static str {
        match self {
            Self::Layer => "layer",
            Self::Window => "window",
        }
    }
}

/// Footer button attached to a [`Page`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Button {
    /// Action identifier returned in click events.
    pub id: String,
    /// Button text label.
    pub label: String,
    /// Visual style.
    pub style: ButtonStyle,
}

impl Button {
    /// Creates a new footer button with default styling.
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            style: ButtonStyle::Default,
        }
    }

    /// Sets the button visual style.
    #[must_use]
    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    pub(crate) fn to_value(&self) -> Value {
        let mut entries = vec![
            ("id".to_string(), Value::from(self.id.as_str())),
            ("label".to_string(), Value::from(self.label.as_str())),
        ];
        if let Some(style) = self.style.as_wire() {
            entries.push(("style".to_string(), Value::from(style)));
        }
        Value::Map(entries)
    }
}

/// Single entry inside a [`Item::list`] widget.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ListEntry {
    /// Entry identifier returned in click events.
    pub id: String,
    /// Primary left-aligned title.
    pub title: String,
    /// Secondary right-aligned label / value.
    pub subtitle: String,
    /// Optional icon name or `"peer:<chat_id>"` / `"emoji:<id>"`.
    pub icon: Option<String>,
}

impl ListEntry {
    /// Creates a new list entry with title and right-aligned subtitle.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            icon: None,
        }
    }

    /// Attaches a built-in icon, plugin icon, `"peer:<id>"` avatar, or `"emoji:<id>"`.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    fn into_value(self) -> Value {
        let mut entries = vec![
            ("id".to_string(), Value::Text(self.id)),
            ("title".to_string(), Value::Text(self.title)),
            ("subtitle".to_string(), Value::Text(self.subtitle)),
        ];
        if let Some(icon) = self.icon {
            entries.push(("icon".to_string(), Value::Text(icon)));
        }
        Value::Map(entries)
    }
}

/// Single tab definition inside an [`Item::tabs`] widget.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Tab {
    /// Tab identifier reported as `value` in change events.
    pub id: String,
    /// Tab bar label.
    pub label: String,
    /// Child items displayed while this tab is active.
    pub items: Vec<Item>,
}

impl Tab {
    /// Creates a new tab with the given id, label, and child items.
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>, items: Vec<Item>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items,
        }
    }

    fn into_value(self) -> Value {
        Value::Map(vec![
            ("id".to_string(), Value::Text(self.id)),
            ("label".to_string(), Value::Text(self.label)),
            (
                "items".to_string(),
                Value::Array(self.items.into_iter().map(Item::into_value).collect()),
            ),
        ])
    }
}

/// Single UI node inside a [`Page`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Item {
    entries: Vec<(String, Value)>,
}

impl Item {
    fn of_type(kind: &str) -> Self {
        Self {
            entries: vec![("type".to_string(), Value::from(kind))],
        }
    }

    fn push(mut self, key: &str, value: Value) -> Self {
        self.entries.push((key.to_string(), value));
        self
    }

    /// Section header label.
    #[must_use]
    pub fn header(text: impl Into<String>) -> Self {
        Self::of_type("header").push("text", Value::Text(text.into()))
    }

    /// Body text paragraph.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::of_type("text").push("text", Value::Text(text.into()))
    }

    /// Horizontal visual divider.
    #[must_use]
    pub fn divider() -> Self {
        Self::of_type("divider")
    }

    /// External or deep-link item.
    #[must_use]
    pub fn link(label: impl Into<String>, url: impl Into<String>) -> Self {
        Self::of_type("link")
            .push("label", Value::Text(label.into()))
            .push("url", Value::Text(url.into()))
    }

    /// Boolean toggle switch.
    #[must_use]
    pub fn toggle(id: impl Into<String>, label: impl Into<String>, value: bool) -> Self {
        Self::of_type("toggle")
            .push("id", Value::Text(id.into()))
            .push("label", Value::Text(label.into()))
            .push("value", Value::Bool(value))
    }

    /// Clickable button item.
    #[must_use]
    pub fn button(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::of_type("button")
            .push("id", Value::Text(id.into()))
            .push("label", Value::Text(label.into()))
    }

    /// Text input field.
    #[must_use]
    pub fn input(
        id: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        Self::of_type("input")
            .push("id", Value::Text(id.into()))
            .push("label", Value::Text(label.into()))
            .push("value", Value::Text(value.into()))
    }

    /// Single-choice dropdown / option selector.
    #[must_use]
    pub fn select(
        id: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
        options: &[(&str, &str)],
    ) -> Self {
        let encoded: Vec<Value> = options
            .iter()
            .map(|(opt_val, opt_label)| {
                Value::Map(vec![
                    ("value".to_string(), Value::from(*opt_val)),
                    ("label".to_string(), Value::from(*opt_label)),
                ])
            })
            .collect();
        Self::of_type("select")
            .push("id", Value::Text(id.into()))
            .push("label", Value::Text(label.into()))
            .push("value", Value::Text(value.into()))
            .push("options", Value::Array(encoded))
    }

    /// Integer range slider.
    #[must_use]
    pub fn slider(
        id: impl Into<String>,
        label: impl Into<String>,
        value: i64,
        min: i64,
        max: i64,
        step: i64,
    ) -> Self {
        Self::of_type("slider")
            .push("id", Value::Text(id.into()))
            .push("label", Value::Text(label.into()))
            .push("value", Value::Int(value))
            .push("min", Value::Int(min))
            .push("max", Value::Int(max))
            .push("step", Value::Int(step))
    }

    /// Chat picker control.
    #[must_use]
    pub fn chat(id: impl Into<String>, label: impl Into<String>, value: i64) -> Self {
        Self::of_type("chat")
            .push("id", Value::Text(id.into()))
            .push("label", Value::Text(label.into()))
            .push("value", Value::Int(value))
    }

    /// Progress bar (`value` clamped in `0.0..=1.0`, sent to host as integer `0..=100`).
    #[must_use]
    pub fn progress(label: impl Into<String>, value: f64) -> Self {
        let pct = (value.clamp(0.0, 1.0) * 100.0).round() as i64;
        Self::of_type("progress")
            .push("label", Value::Text(label.into()))
            .push("value", Value::Int(pct))
    }

    /// Card container with an optional native Telegram section title.
    #[must_use]
    pub fn card_titled(title: impl Into<String>, items: Vec<Self>) -> Self {
        Self::of_type("card")
            .push("title", Value::Text(title.into()))
            .push(
                "items",
                Value::Array(items.into_iter().map(Self::into_value).collect()),
            )
    }

    /// Native Telegram segmented tab bar (`Ui::SettingsSlider`).
    #[must_use]
    pub fn tabs(id: impl Into<String>, active: impl Into<String>, tabs: Vec<Tab>) -> Self {
        Self::of_type("tabs")
            .push("id", Value::Text(id.into()))
            .push("value", Value::Text(active.into()))
            .push(
                "tabs",
                Value::Array(tabs.into_iter().map(Tab::into_value).collect()),
            )
    }

    /// Clickable list of rows with optional avatars/icons and right-aligned subtitles.
    #[must_use]
    pub fn list(entries: Vec<ListEntry>) -> Self {
        Self::of_type("list").push(
            "items",
            Value::Array(entries.into_iter().map(ListEntry::into_value).collect()),
        )
    }

    /// Crisp vector SVG image rendered natively via `QSvgRenderer` (up to 512x512 logical px).
    #[must_use]
    pub fn svg_image(svg: impl Into<Vec<u8>>, width: i64, height: i64) -> Self {
        Self::of_type("image")
            .push("kind", Value::from("svg"))
            .push("data", Value::Bytes(svg.into()))
            .push("width", Value::Int(width.clamp(1, 512)))
            .push("height", Value::Int(height.clamp(1, 512)))
    }

    /// Monospace code block.
    #[must_use]
    pub fn code(text: impl Into<String>) -> Self {
        Self::of_type("code").push("text", Value::Text(text.into()))
    }

    /// Horizontal row container holding up to 4 child items.
    #[must_use]
    pub fn row(items: Vec<Self>) -> Self {
        Self::of_type("row").push(
            "items",
            Value::Array(items.into_iter().map(Self::into_value).collect()),
        )
    }

    /// Vertical column container.
    #[must_use]
    pub fn column(items: Vec<Self>) -> Self {
        Self::of_type("column").push(
            "items",
            Value::Array(items.into_iter().map(Self::into_value).collect()),
        )
    }

    /// Card container wrapping child items.
    #[must_use]
    pub fn card(items: Vec<Self>) -> Self {
        Self::of_type("card").push(
            "items",
            Value::Array(items.into_iter().map(Self::into_value).collect()),
        )
    }

    /// Adds a descriptive hint below the item.
    #[must_use]
    pub fn hint(self, hint: impl Into<String>) -> Self {
        self.push("hint", Value::Text(hint.into()))
    }

    /// Adds placeholder text for an input item.
    #[must_use]
    pub fn placeholder(self, text: impl Into<String>) -> Self {
        self.push("placeholder", Value::Text(text.into()))
    }

    /// Marks an input item as masked secret text.
    #[must_use]
    pub fn secret(self, enabled: bool) -> Self {
        if enabled {
            self.push("password", Value::Bool(true))
        } else {
            self
        }
    }

    /// Attaches an icon name (built-in icon, plugin icon, `"peer:<id>"`, or `"emoji:<id>"`).
    #[must_use]
    pub fn icon(self, icon: impl Into<String>) -> Self {
        self.push("icon", Value::Text(icon.into()))
    }

    /// Sets text typography/color style (`"title"`, `"subtitle"`, `"muted"`, `"accent"`, `"danger"`).
    #[must_use]
    pub fn text_style(self, style: impl Into<String>) -> Self {
        self.push("style", Value::Text(style.into()))
    }

    /// Sets accessible tooltip / alt text on an image item.
    #[must_use]
    pub fn alt(self, text: impl Into<String>) -> Self {
        self.push("alt", Value::Text(text.into()))
    }

    /// Marks an input item as multi-line.
    #[must_use]
    pub fn multiline(self, enabled: bool) -> Self {
        if enabled {
            self.push("multiline", Value::Bool(true))
        } else {
            self
        }
    }

    /// Sets button visual style.
    #[must_use]
    pub fn style(self, style: ButtonStyle) -> Self {
        match style.as_wire() {
            Some(name) => self.push("style", Value::from(name)),
            None => self,
        }
    }

    /// Enables long-click / right-click events on this item.
    #[must_use]
    pub fn long_click(self, enabled: bool) -> Self {
        if enabled {
            self.push("long_click", Value::Bool(true))
        } else {
            self
        }
    }

    /// Converts this item into its CBOR representation.
    #[must_use]
    pub fn into_value(self) -> Value {
        Value::Map(self.entries)
    }
}

/// Complete settings page, dialog, or window layout.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Page {
    title: String,
    items: Vec<Item>,
    buttons: Vec<Button>,
}

impl Page {
    /// Creates an empty page with the given title.
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            items: Vec::new(),
            buttons: Vec::new(),
        }
    }

    /// Appends a section header.
    #[must_use]
    pub fn header(mut self, text: impl Into<String>) -> Self {
        self.items.push(Item::header(text));
        self
    }

    /// Appends a text paragraph.
    #[must_use]
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.items.push(Item::text(text));
        self
    }

    /// Appends a divider line.
    #[must_use]
    pub fn divider(mut self) -> Self {
        self.items.push(Item::divider());
        self
    }

    /// Appends an arbitrary [`Item`].
    #[must_use]
    pub fn item(mut self, item: Item) -> Self {
        self.items.push(item);
        self
    }

    /// Appends a footer [`Button`].
    #[must_use]
    pub fn button(mut self, button: Button) -> Self {
        self.buttons.push(button);
        self
    }

    /// Serializes this page into the CBOR map accepted by host UI endpoints.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut entries = vec![
            ("title".to_string(), Value::from(self.title.as_str())),
            (
                "items".to_string(),
                Value::Array(self.items.iter().cloned().map(Item::into_value).collect()),
            ),
        ];
        if !self.buttons.is_empty() {
            entries.push((
                "buttons".to_string(),
                Value::Array(self.buttons.iter().map(Button::to_value).collect()),
            ));
        }
        Value::Map(entries)
    }
}

/// Badge icon or miniature image displayed next to a user's name (`ui.badges`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct BadgeItem {
    /// Identifier reported in `badge.click` events.
    pub id: String,
    /// Built-in icon name, plugin custom icon name, or `"emoji:<id>"`.
    pub icon: Option<String>,
    /// Raw PNG or JPEG bytes (up to 128x128, 64 KiB).
    pub image: Option<Vec<u8>>,
    /// Tooltip text shown on hover.
    pub tooltip: String,
}

impl BadgeItem {
    pub(crate) fn to_value(&self) -> Value {
        let mut entries = vec![
            ("id".to_string(), Value::from(self.id.as_str())),
            ("tooltip".to_string(), Value::from(self.tooltip.as_str())),
        ];
        if let Some(ref icon) = self.icon {
            entries.push(("icon".to_string(), Value::from(icon.as_str())));
        }
        if let Some(ref image) = self.image {
            entries.push(("image".to_string(), Value::Bytes(image.clone())));
        }
        Value::Map(entries)
    }
}

/// Implemented by `#[derive(SettingOption)]` on enums used in `select` settings.
pub trait SettingOption: Sized {
    /// Wire identifier stored in `storage` and select items.
    fn option_id(&self) -> &'static str;

    /// Parses a stored wire identifier back into an enum variant.
    fn from_option_id(id: &str) -> Option<Self>;

    /// Lists `(id, label)` pairs for UI rendering.
    fn options() -> &'static [(&'static str, &'static str)];
}

/// Implemented by `#[derive(Settings)]` for declarative plugin settings.
pub trait SettingsSchema: Sized {
    /// Storage keys marked `export` for `.fgpls` settings export.
    const EXPORT_KEYS: &'static [&'static str];

    /// Loads persisted values from plugin storage, falling back to field defaults.
    fn load(ctx: &Context) -> Result<Self>;

    /// Persists all fields into plugin storage.
    fn save(&self, ctx: &Context) -> Result<()>;

    /// Builds the settings UI [`Page`] representing current values.
    #[must_use]
    fn to_page(&self) -> Page;

    /// Applies an incoming settings UI change event and persists the changed field.
    /// Returns `Ok(true)` when a field matched and changed.
    fn apply_event(&mut self, event: &SettingEvent, ctx: &Context) -> Result<bool>;
}

/// Implemented by `#[derive(Dialog)]` for declarative modal dialogs and windows.
pub trait DialogSchema {
    /// Builds the [`Page`] representation of this dialog.
    #[must_use]
    fn to_page(&self) -> Page;

    /// Default presentation mode when opened as a window.
    #[must_use]
    fn default_mode() -> WindowMode {
        WindowMode::Layer
    }

    /// Shows this schema as the plugin's modal dialog (`ui.dialog`).
    fn show_dialog(&self, ctx: &Context) -> Result<()> {
        ctx.ui().dialog(&self.to_page())
    }

    /// Shows this schema as a named plugin window (`ui.window`).
    fn show_window(&self, ctx: &Context, window_id: &str) -> Result<()> {
        ctx.ui()
            .window(window_id, &self.to_page(), Self::default_mode())
    }

    /// Updates an already-open named plugin window.
    fn update_window(&self, ctx: &Context, window_id: &str) -> Result<()> {
        ctx.ui().update_window(window_id, &self.to_page())
    }
}
