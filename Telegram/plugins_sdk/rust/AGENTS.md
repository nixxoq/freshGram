# Rust Plugin SDK Guardrails

- **`plugins_ui.cpp` wire contract**:
  - `select` options must use key `"value"` (not `"id"`), or `plugins_ui.cpp` drops the widget.
  - `progress` `"value"` must be an integer `0..=100` (not `f64`).
  - Secret text inputs must use flag `"password"` (not `"secret"`).
  - Real chat avatars (`icon: "peer:<chat_id>"`) require `chat.info` or `chats.list` permission.
- **Native Telegram UI first**: Inside plugin settings and dashboard panels, prefer native Telegram widgets (`tabs`, `card_titled`, `row`/`column`, `progress`, `list` + `peer:<id>`) over embedded SVGs, which scale down awkwardly in narrow panels and do not inherit custom Telegram themes.
- **CBOR `Vec<u8>` deserialization**: Keep `ValueDeserializer::deserialize_seq` handling `Value::Bytes` via `BytesSeqAccess` so `serde` structs with `Vec<u8>` fields decode across all 26 namespaces.
- **Settings macro dispatch**: `#[plugin(settings = ...)]` must skip auto `settings.open` when `#[on_settings_open]` is present, and must always invoke `#[on_settings_change]` on `settings.click` even when `apply_event` returns `Ok(false)`.
