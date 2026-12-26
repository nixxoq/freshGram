use fgpl_cbor::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextEntity {
    pub kind: String,
    pub offset: i64,
    pub length: i64,
    pub extra: String,
    pub id: i64,
}

impl TextEntity {
    #[must_use]
    pub fn to_cbor(&self) -> Value {
        let mut entries = vec![
            ("type".to_string(), Value::Text(self.kind.clone())),
            ("offset".to_string(), Value::Int(self.offset)),
            ("length".to_string(), Value::Int(self.length)),
        ];
        match self.kind.as_str() {
            "text_url" if !self.extra.is_empty() => {
                entries.push(("url".to_string(), Value::Text(self.extra.clone())));
            }
            "pre" if !self.extra.is_empty() => {
                entries.push(("language".to_string(), Value::Text(self.extra.clone())));
            }
            "custom_emoji" if self.id != 0 => {
                entries.push(("custom_emoji_id".to_string(), Value::Int(self.id)));
            }
            "mention_name" if self.id != 0 => {
                entries.push(("user_id".to_string(), Value::Int(self.id)));
            }
            _ => {}
        }
        Value::Map(entries)
    }

    pub fn from_cbor(val: &Value) -> Option<Self> {
        let kind = val.find("type")?.as_text()?.to_string();
        let offset = val.find("offset")?.as_int()?;
        let length = val.find("length")?.as_int()?;
        if offset < 0 || length <= 0 {
            return None;
        }
        let extra = val
            .find("url")
            .or_else(|| val.find("language"))
            .and_then(Value::as_text)
            .unwrap_or("")
            .to_string();
        let id = val
            .find("custom_emoji_id")
            .or_else(|| val.find("user_id"))
            .and_then(Value::as_int)
            .unwrap_or(0);
        Some(Self {
            kind,
            offset,
            length,
            extra,
            id,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedMarkup {
    pub text: String,
    pub entities: Vec<TextEntity>,
}

fn utf16_len(s: &str) -> i64 {
    s.encode_utf16().count() as i64
}

/// Parses Telegram-flavored Markdown (`**bold**`, `__italic__`, `~~strike~~`, `||spoiler||`,
/// `` `code` ``, `[text](url)`) into plain text + UTF-16 [`TextEntity`] list.
pub fn parse_markdown(input: &str) -> Result<ParsedMarkup, String> {
    let mut text = String::with_capacity(input.len());
    let mut entities = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let rest = &input[i..];
        let matched_delim = [
            ("**", "bold"),
            ("__", "italic"),
            ("~~", "strike"),
            ("||", "spoiler"),
            ("`", "code"),
        ]
        .into_iter()
        .find(|(d, _)| rest.starts_with(d));

        if let Some((delim, kind)) = matched_delim {
            let after = &rest[delim.len()..];
            if let Some(end) = after.find(delim) {
                let inner = &after[..end];
                let offset = utf16_len(&text);
                text.push_str(inner);
                let length = utf16_len(inner);
                if length > 0 {
                    entities.push(TextEntity {
                        kind: kind.to_string(),
                        offset,
                        length,
                        extra: String::new(),
                        id: 0,
                    });
                }
                i += delim.len() + end + delim.len();
                continue;
            }
            return Err(format!("unclosed markdown delimiter `{delim}`"));
        }

        if rest.starts_with('[')
            && let Some(close_br) = rest.find("](")
            && let Some(close_p) = rest[close_br + 2..].find(')')
        {
            let label = &rest[1..close_br];
            let url = &rest[close_br + 2..close_br + 2 + close_p];
            let offset = utf16_len(&text);
            text.push_str(label);
            let length = utf16_len(label);
            if length > 0 {
                entities.push(TextEntity {
                    kind: "text_url".to_string(),
                    offset,
                    length,
                    extra: url.to_string(),
                    id: 0,
                });
            }
            i += close_br + 2 + close_p + 1;
            continue;
        }

        let ch = rest.chars().next().expect("non-empty rest");
        text.push(ch);
        i += ch.len_utf8();
    }

    Ok(ParsedMarkup { text, entities })
}

/// Parses Telegram-flavored HTML (`<b>`, `<i>`, `<u>`, `<s>`, `<code>`, `<pre>`, `<tg-spoiler>`, `<a href="...">`, `<br>`).
pub fn parse_html(input: &str) -> Result<ParsedMarkup, String> {
    let mut text = String::with_capacity(input.len());
    let mut entities = Vec::new();
    let mut stack: Vec<(String, String, i64, String)> = Vec::new();
    let mut i = 0usize;

    while i < input.len() {
        let rest = &input[i..];
        if let Some(after_lt) = rest.strip_prefix('<') {
            let Some(close) = after_lt.find('>') else {
                return Err("unclosed HTML tag".to_string());
            };
            let tag = after_lt[..close].trim();
            i += close + 2;
            if tag.eq_ignore_ascii_case("br") || tag.eq_ignore_ascii_case("br/") {
                text.push('\n');
                continue;
            }
            if let Some(closing) = tag.strip_prefix('/') {
                let name = closing.trim().to_ascii_lowercase();
                let Some((open_name, kind, offset, extra)) = stack.pop() else {
                    return Err(format!("unexpected closing tag </{name}>"));
                };
                if open_name != name {
                    return Err(format!(
                        "mismatched closing tag </{name}> for <{open_name}>"
                    ));
                }
                let length = utf16_len(&text) - offset;
                if length > 0 {
                    entities.push(TextEntity {
                        kind,
                        offset,
                        length,
                        extra,
                        id: 0,
                    });
                }
            } else {
                let mut parts = tag.splitn(2, char::is_whitespace);
                let name = parts.next().unwrap_or("").to_ascii_lowercase();
                let attrs = parts.next().unwrap_or("");
                let (kind, extra) = match name.as_str() {
                    "b" | "strong" => ("bold", String::new()),
                    "i" | "em" => ("italic", String::new()),
                    "u" => ("underline", String::new()),
                    "s" | "strike" | "del" => ("strike", String::new()),
                    "code" => ("code", String::new()),
                    "pre" => ("pre", String::new()),
                    "tg-spoiler" => ("spoiler", String::new()),
                    "blockquote" => ("blockquote", String::new()),
                    "a" => {
                        let href = extract_attr(attrs, "href")
                            .ok_or_else(|| "<a> tag missing href".to_string())?;
                        ("text_url", href)
                    }
                    other => return Err(format!("unsupported HTML tag <{other}>")),
                };
                stack.push((name, kind.to_string(), utf16_len(&text), extra));
            }
            continue;
        }
        if rest.starts_with('&')
            && let Some(semi) = rest.find(';')
        {
            let ent = &rest[1..semi];
            let decoded = match ent {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                _ => None,
            };
            if let Some(ch) = decoded {
                text.push(ch);
                i += semi + 1;
                continue;
            }
        }
        let ch = rest.chars().next().expect("non-empty rest");
        text.push(ch);
        i += ch.len_utf8();
    }

    if let Some((open, _, _, _)) = stack.pop() {
        return Err(format!("unclosed HTML tag <{open}>"));
    }
    Ok(ParsedMarkup { text, entities })
}

fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=");
    let pos = attrs.find(&needle)?;
    let rest = attrs[pos + needle.len()..].trim_start();
    if let Some(after) = rest.strip_prefix('"') {
        let end = after.find('"')?;
        Some(after[..end].to_string())
    } else if let Some(after) = rest.strip_prefix('\'') {
        let end = after.find('\'')?;
        Some(after[..end].to_string())
    } else {
        Some(rest.split_whitespace().next()?.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_markdown_and_html() {
        let md = parse_markdown("Hi **bold** and [link](https://example.com)").unwrap();
        assert_eq!(md.text, "Hi bold and link");
        assert_eq!(md.entities.len(), 2);
        assert_eq!(md.entities[0].kind, "bold");
        assert_eq!(md.entities[1].extra, "https://example.com");

        let html = parse_html("<b>hi</b><br><i>there</i>").unwrap();
        assert_eq!(html.text, "hi\nthere");
        assert_eq!(html.entities.len(), 2);
    }
}
