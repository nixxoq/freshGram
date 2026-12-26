use fgpl_cbor::Value;

pub const MAX_ITEMS: usize = 64;
pub const MAX_LABEL: usize = 120;
pub const MAX_TEXT: usize = 1000;
pub const MAX_VALUE: usize = 1000;
pub const MAX_OPTIONS: usize = 16;
pub const MAX_LONG_VALUE: usize = 4096;
pub const MAX_HINT: usize = 300;
pub const MAX_URL: usize = 512;
pub const MAX_BUTTONS: usize = 3;
pub const MAX_BUTTON_LABEL: usize = 40;
pub const MAX_DEPTH: usize = 4;
pub const MAX_NODES: usize = 256;
pub const MAX_BADGES: usize = 4;
pub const MAX_BADGE_TOOLTIP: usize = 80;
pub const MAX_BADGE_IMAGE_BYTES: usize = 64 * 1024;

pub const BUILTIN_ICONS: &[&str] = &[
    "info",
    "settings",
    "search",
    "star",
    "heart",
    "bell",
    "lock",
    "shield",
    "sparkles",
    "translate",
    "copy",
    "share",
    "trash",
    "edit",
    "pin",
    "folder",
    "download",
    "upload",
    "link",
    "eye",
    "mute",
    "check",
    "warning",
    "error",
    "code",
    "bot",
    "user",
    "chat",
    "clock",
    "filter",
];

#[must_use]
pub fn safe_text(text: &str, max_bytes: usize, allow_newlines: bool) -> bool {
    if text.len() > max_bytes {
        return false;
    }
    text.chars().all(|ch| {
        if ch == '\n' {
            allow_newlines
        } else {
            !ch.is_control()
        }
    })
}

#[must_use]
pub fn valid_icon_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

#[must_use]
pub fn valid_emoji_icon(name: &str) -> bool {
    name.strip_prefix("emoji:")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

#[must_use]
pub fn valid_rich_icon(name: &str) -> bool {
    valid_emoji_icon(name)
        || name
            .strip_prefix("peer:")
            .is_some_and(|id| id.parse::<i64>().is_ok())
}

#[must_use]
pub fn valid_window_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

pub fn validate_page(page: &Value) -> Result<Value, String> {
    let title = page
        .find("title")
        .and_then(Value::as_text)
        .ok_or_else(|| "page is missing title".to_string())?;
    if title.is_empty() || !safe_text(title, MAX_LABEL, false) {
        return Err("invalid page title".to_string());
    }
    let items = page
        .find("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "page is missing items".to_string())?;
    if items.len() > MAX_ITEMS {
        return Err("too many page items".to_string());
    }
    let mut nodes = 0usize;
    for item in items {
        validate_item(item, 0, &mut nodes)?;
    }
    if let Some(buttons) = page.find("buttons") {
        let list = buttons
            .as_array()
            .ok_or_else(|| "buttons must be an array".to_string())?;
        if list.len() > MAX_BUTTONS {
            return Err("too many page buttons".to_string());
        }
        for button in list {
            let id = button
                .find("id")
                .and_then(Value::as_text)
                .ok_or_else(|| "button missing id".to_string())?;
            let label = button
                .find("label")
                .and_then(Value::as_text)
                .ok_or_else(|| "button missing label".to_string())?;
            if id.is_empty() || !safe_text(label, MAX_BUTTON_LABEL, false) {
                return Err("invalid button definition".to_string());
            }
        }
    }
    Ok(page.clone())
}

fn validate_item(item: &Value, depth: usize, nodes: &mut usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("UI tree exceeds maximum nesting depth".to_string());
    }
    *nodes += 1;
    if *nodes > MAX_NODES {
        return Err("UI tree exceeds maximum node count".to_string());
    }
    let kind = item
        .find("type")
        .and_then(Value::as_text)
        .ok_or_else(|| "UI item missing type".to_string())?;
    match kind {
        "header" | "text" | "code" => {
            let text = item
                .find("text")
                .and_then(Value::as_text)
                .ok_or_else(|| format!("{kind} missing text"))?;
            let limit = if kind == "header" {
                MAX_LABEL
            } else {
                MAX_LONG_VALUE
            };
            if !safe_text(text, limit, kind != "header") {
                return Err(format!("invalid {kind} text"));
            }
        }
        "divider" => {}
        "link" => {
            let url = item
                .find("url")
                .and_then(Value::as_text)
                .ok_or_else(|| "link missing url".to_string())?;
            if url.len() > MAX_URL || !(url.starts_with("https://") || url.starts_with("tg://")) {
                return Err("invalid link url".to_string());
            }
        }
        "toggle" | "button" | "input" | "select" | "slider" | "chat" | "progress" | "image"
        | "list" | "table" => {
            if let Some(hint) = item.find("hint").and_then(Value::as_text)
                && !safe_text(hint, MAX_HINT, true)
            {
                return Err("invalid item hint".to_string());
            }
            if kind == "select"
                && let Some(opts) = item.find("options").and_then(Value::as_array)
                && opts.len() > MAX_OPTIONS
            {
                return Err("too many select options".to_string());
            }
        }
        "row" | "column" | "card" | "page" => {
            if let Some(children) = item.find("items").and_then(Value::as_array) {
                for child in children {
                    validate_item(child, depth + 1, nodes)?;
                }
            }
        }
        "tabs" => {
            if let Some(tabs) = item.find("tabs").and_then(Value::as_array) {
                for tab in tabs {
                    if let Some(children) = tab.find("items").and_then(Value::as_array) {
                        for child in children {
                            validate_item(child, depth + 1, nodes)?;
                        }
                    }
                }
            }
        }
        other => return Err(format!("unknown UI item type `{other}`")),
    }
    Ok(())
}

pub fn validate_badges(items: &Value) -> Result<Value, String> {
    let list = items
        .as_array()
        .ok_or_else(|| "badges must be an array".to_string())?;
    if list.len() > MAX_BADGES {
        return Err("too many badges".to_string());
    }
    for item in list {
        let id = item
            .find("id")
            .and_then(Value::as_text)
            .ok_or_else(|| "badge missing id".to_string())?;
        if id.is_empty() || id.len() > 64 {
            return Err("invalid badge id".to_string());
        }
        if let Some(tip) = item.find("tooltip").and_then(Value::as_text)
            && !safe_text(tip, MAX_BADGE_TOOLTIP, false)
        {
            return Err("invalid badge tooltip".to_string());
        }
        if let Some(image) = item.find("image").and_then(Value::as_bytes)
            && image.len() > MAX_BADGE_IMAGE_BYTES
        {
            return Err("badge image too large".to_string());
        }
    }
    Ok(items.clone())
}
