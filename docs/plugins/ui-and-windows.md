# 3. Native Telegram UI & Windows

freshGram renders plugin UI natively with its own Qt6 Telegram widgets. Your plugin sends a declarative `Page` tree over CBOR, and freshGram renders it with native animations, ripple effects, typography, scrollbars, and full Light/Dark/custom-theme integration.

All UI builders live in `freshgram::ui`:

```rust
use freshgram::ui::{Button, ButtonStyle, Item, ListEntry, Page, Tab, WindowMode};
```

---

## UI Surfaces

A `Page` can be displayed on three surfaces:

| Surface | API Calls | Permission | Events Delivered |
|---|---|---|---|
| **Settings Page** | `ctx.ui().settings_page(&page)`<br>`ctx.ui().open_settings()` | `ui.settings_page` | `settings.open`, `settings.change`, `settings.click`, `settings.long_click` |
| **Modal Dialog** | `ctx.ui().dialog(&page)`<br>`ctx.ui().close_dialog()` | `ui.dialog` | `dialog.change`, `dialog.click`, `dialog.long_click`, `dialog.close` |
| **Named Window / Layer** | `ctx.ui().window(id, &page, mode)`<br>`ctx.ui().update_window(id, &page)`<br>`ctx.ui().close_window(id)` | `ui.dialog` | `window.change`, `window.click`, `window.long_click`, `window.close` (all include `ev.window == id`) |

### `WindowMode`
- `WindowMode::Layer` — opens a modal Telegram box layered over the main window (great for quick summaries and confirmations).
- `WindowMode::Window` — opens a separate top-level floating panel (`Ui::SeparatePanel`) that stays open alongside chats and can be refreshed live via `ctx.ui().update_window(id, &page)`.

### In-Place Diff Updates
When you call `settings_page(&page)` or `update_window(id, &page)`:
- If the widget structure (`type`, `id`, container sizes, list entries) is unchanged, freshGram updates values, labels, subtitles, and progress bars **in place** without resetting scroll position or stealing input focus.
- If the structure changes (for example, expanding a chat card or switching a filter that changes the number of rows), freshGram smoothly rebuilds the layout.

---

## Complete `Item` Widget Catalog

### Text & Structure

```rust
Item::header("Section Title")
Item::text("Body text")
Item::text("3m 42s").text_style("title")      // large bold Telegram boxTitle
Item::text("ACTIVE").text_style("muted")      // subtle divider caption
Item::text("Warning").text_style("danger")    // error red
Item::text("Highlight").text_style("accent")  // active theme accent color
Item::code("SELECT * FROM stats;")            // selectable monospace block
Item::divider()                               // native Telegram section divider
Item::link("Open Docs", "https://example.com") // opens https:// or tg:// link
```

Supported `.text_style(...)` values: `"title"`, `"subtitle"`, `"muted"`, `"accent"`, `"danger"`.

### Layout Containers

```rust
// Divided native section with an optional subsection title
Item::card_titled("Overview", vec![
    // Side-by-side equal-width columns (great for KPI cards)
    Item::row(vec![
        Item::column(vec![
            Item::text("ACTIVE").text_style("muted"),
            Item::text("14m 20s").text_style("title"),
        ]),
        Item::column(vec![
            Item::text("IDLE / AFK").text_style("muted"),
            Item::text("2m 10s").text_style("title"),
        ]),
        Item::column(vec![
            Item::text("FOCUS").text_style("muted"),
            Item::text("87%").text_style("title"),
        ]),
    ]),
])
```

`Item::card(items)` renders the same divided block without a title.

### Segmented Tabs (`Ui::SettingsSlider`)

Native Telegram horizontal tab bar — ideal for switching time periods (`Today | 7 Days | 30 Days | All Time`) or views in a single click:

```rust
Item::tabs(
    "period",
    current_period_id,
    vec![
        Tab::new("today", "Today", Vec::new()),
        Tab::new("7d", "7 Days", Vec::new()),
        Tab::new("30d", "30 Days", Vec::new()),
        Tab::new("all", "All Time", Vec::new()),
    ],
)
```

When a tab is clicked, freshGram emits a `window.change` / `settings.change` event with `ev.id == "period"` and `ev.value.as_str() == Some("7d")`. You can either place child items inside each `Tab::new(id, label, items)` or leave `items` empty and re-render the shared body below on change.

### Progress Bars

```rust
// Pass a fraction in 0.0..=1.0; the SDK encodes it as an integer percentage (0..=100) for the host.
Item::progress("Morning (06–12) · 12m 30s", 0.42)
```

Renders a native Telegram label with right-aligned percentage and a rounded progress bar colored in the user's active Telegram theme accent color.

### Interactive Controls

```rust
// Toggle switch
Item::toggle("enabled", "Track background chats", true)
    .icon("settings")
    .hint("Optional muted explanation shown below the row.")

// Single-choice picker (opens native Telegram SingleChoiceBox)
Item::select(
    "chat_type",
    "Chat type",
    "all",
    &[
        ("all", "All chats"),
        ("private", "Private DMs"),
        ("group", "Groups"),
        ("channel", "Channels"),
    ],
)
.icon("chats")

// Discrete integer slider
Item::slider("afk_seconds", "AFK threshold (sec)", 120, 30, 600, 15)

// Text / password / multiline input (auto-debounced 600ms + flush on blur)
Item::input("api_token", "API Token", current_token)
    .placeholder("Paste token here")
    .secret(true)

// Telegram chat picker (opens native recipient chooser)
Item::chat("target_chat", "Forward destination", current_chat_id)

// Clickable action row
Item::button("open_dashboard", "Open Interactive Dashboard")
    .icon("stats")
    .style(ButtonStyle::Primary)   // Default | Primary | Danger
    .long_click(true)              // also emit *.long_click on right-click
```

### Clickable Lists with Real Telegram Chat Avatars

`Item::list` renders native rows with a left-aligned title, a right-aligned subtitle, and an optional icon or live Telegram avatar:

```rust
let entries = vec![
    ListEntry::new("expand:1383601779", "Alice", "12m 10s · 58%")
        .icon("peer:1383601779"),   // real circular Telegram avatar!
    ListEntry::new("expand:6452350296", "Team Group", "8m 45s · 42%")
        .icon("peer:6452350296"),
];
Item::list(entries)
```

Clicking a row sends `window.click` / `settings.click` with `ev.id == "expand:1383601779"`.

> **Permissions for rich icons:**
> - `"peer:<chat_id>"` renders the live circular Telegram userpic/group photo, **provided your plugin has `chat.info` or `chats.list` granted** (and Streamer Mode is off). Without one of those permissions, freshGram omits the avatar for privacy.
> - `"emoji:<custom_emoji_id>"` renders a Telegram custom emoji thumbnail.

### Footer Buttons (`Page::button`)

A `Page` accepts up to **3** footer buttons:

```rust
Page::new("Reset Screen Time?")
    .text("This permanently deletes all local Screen Time history from SQLite.")
    .button(Button::new("cancel_reset", "Cancel"))
    .button(Button::new("confirm_reset", "Delete all").style(ButtonStyle::Danger))
```

- In modal dialogs (`WindowMode::Layer` / `ctx.ui().dialog`), footer buttons appear in the standard dialog button bar.
- In standalone windows (`WindowMode::Window`) and settings pages, footer buttons appear as clean divider-separated action rows at the bottom.

### Embedded Images (`Item::svg_image`)

`Item::svg_image(svg_bytes, width, height).alt("description")` renders an SVG via Qt's `QSvgRenderer` up to `512×512` logical pixels.

> **Design recommendation:** Standalone windows and settings boxes use Telegram's `boxWideWidth` (~380px inner width). Wide SVGs get scaled down to fit, which makes small labels hard to read and breaks custom Telegram color themes. Prefer **native Telegram widgets** (`tabs`, `card_titled`, `row`/`column`, `progress`, and `list` with `peer:<id>` avatars) for metrics, breakdowns, and dashboards — they are always sharp, accessible, and match every user theme automatically.

---

## Built-In Icon Catalog

Pass any of these names to `.icon("...")` on `Item::button`, `Item::toggle`, `Item::select`, `Item::chat`, `Item::link`, `ListEntry`, or `#[on_menu(..., icon = "...")]`:

- **Navigation & Actions**: `add`, `cancel`, `clear`, `collapse`, `copy`, `delete`, `download`, `edit`, `expand`, `export`, `forward`, `link`, `pin`, `remove`, `reply`, `report`, `restore`, `search`, `select`, `send`, `share`, `unpin`, `zoom_in`, `zoom_out`
- **Chats & People**: `archive`, `block`, `bot`, `chat`, `chats`, `commands`, `hide`, `mark_read`, `profile`, `show`, `users`
- **Status, Stats & Time**: `hourglass`, `info`, `like`, `notifications`, `premium`, `reactions`, `schedule`, `star`, `stats`, `timer`
- **Media & Content**: `emoji`, `file`, `folder`, `font`, `gif`, `photo`, `qr`, `spoiler`, `stickers`, `translate`
- **Audio & Privacy**: `devices`, `lock`, `mute`, `network`, `night`, `palette`, `permissions`, `phone`, `settings`, `silent`, `sound_off`, `sound_on`, `storage`, `unmute`, `customize`

---

## Validation Limits Enforced by the Host

To prevent malicious or buggy plugins from freezing the UI thread, `fgpl-core` validates every `Page` before passing it to Qt:

| Limit | Value |
|---|---|
| Top-level `items` per page | `64` |
| Total recursive nodes per page | `256` |
| Maximum nesting depth (`row`/`column`/`card`/`tabs`) | `4` |
| Footer `buttons` per page | `3` |
| Options per `select` | `16` |
| `title` / `header` length | `120` bytes (no newlines) |
| `hint` length | `300` bytes |
| `text` / `code` length | `4096` bytes |
| `link` URL | `512` bytes, must start with `https://` or `tg://` |

---

## Toasts & User Badges

### Toasts (`ui.toast`)

```rust
// Simple toast
ctx.ui().toast("Saved!")?;

// Interactive toast with title, style, duration, and action button
use freshgram::api::ToastOptions;

ctx.ui().toast_with(
    "Chat hidden from Screen Time",
    &ToastOptions {
        title: Some("Screen Time".to_string()),
        style: Some("default".to_string()),
        duration: Some(5),
        id: Some("undo_hide".to_string()),
        action_label: Some("Undo".to_string()),
        undo: true,
    },
)?;
```

Handle the user clicking the toast button with `#[on_toast]` and dismissal with `#[on_toast_close]`.

### User Badges (`ui.badges`)

Display up to 4 miniature icons/images next to a specific user's name in chat lists and headers:

```rust
use freshgram::ui::BadgeItem;

ctx.badges().set(
    user_id,
    &[BadgeItem {
        id: "verified_note".to_string(),
        icon: Some("star".to_string()),
        image: None, // or up to 64 KiB PNG/JPEG bytes
        tooltip: "VIP contact".to_string(),
    }],
)?;
```

---

Previous: **[← 2. Macros, Events & Lifecycle](macros-and-lifecycle.md)** · Next: **[4. Storage & Local SQLite →](storage-and-sqlite.md)**
