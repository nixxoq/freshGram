# 6. Host API Reference

Every handler receives `&Context` (`Copy`), which exposes top-level utilities plus all **26 typed host API namespaces**.

---

## Core Types

### `Context` Utilities

```rust
ctx.log("message") -> Result<()>          // Appends to the plugin's log viewer in Settings
ctx.info() -> Result<Value>               // Host metadata: api version, plugin id, granted permissions
ctx.server_time() -> Result<i64>          // Current Telegram server Unix timestamp (seconds)
ctx.unload() -> Result<()>                // Gracefully stops this plugin instance
```

### Strongly-Typed IDs

All Telegram identifiers are newtype wrappers around `i64` (each implements `Copy`, `Clone`, `Debug`, `Eq`, `Ord`, `Hash`, `Serialize`, `Deserialize`, and `.get() -> i64`):

- `ChatId(i64)` — user, group, or channel peer ID
- `UserId(i64)`
- `ChannelId(i64)`
- `MessageId(i64)`
- `TopicId(i64)` — forum topic root message ID (`0` when not in a forum topic)
- `FolderId(i64)`
- `StickerId(i64)`
- `TicketId(i64)` — internal async provider correlation ID

### Error Handling (`freshgram::Error` & `ErrorKind`)

Every fallible API returns `freshgram::Result<T>` (`std::result::Result<T, freshgram::Error>`). Inspect `err.kind()` (`ErrorKind`) for programmatic handling:

| `ErrorKind` | Meaning |
|---|---|
| `Denied` | Missing permission, chat outside user's granted scope, blocked SSRF target, or blocked SQLite statement (`ATTACH`/`PRAGMA`). |
| `Invalid` | Bad argument value, invalid UI page tree, or malformed URL/SQL. |
| `NotFound` | Chat, message, user, folder, or file does not exist (or is restricted/deleted). |
| `Quota` | Storage quota (`storage_mb`) exceeded. |
| `Limit` | Rate limit, timer count limit, or payload size cap exceeded. |
| `Unavailable` | Feature/provider not available in the current state (e.g. passcode locked or offline). |
| `Failed` | Host or Telegram server returned an operation error. |
| `Cancelled` | User dismissed a file picker or save dialog. |
| `Transport` | IPC or CBOR decoding error. |

---

## All 26 Host API Namespaces

### 1. `ctx.messages()` — Messages & Lifecycle

| Method | Signature | Permission |
|---|---|---|
| `send` | `(&self, chat: ChatId, text: &str) -> Result<Sent>` | `messages.send` |
| `send_with` | `(&self, chat: ChatId, text: &str, options: &SendOptions) -> Result<Sent>` | `messages.send` |
| `send_async` | `(&self, chat: ChatId, text: &str, options: &SendOptions) -> HostFuture<Sent>` | `messages.send` (+ `messages.ids` if `wait_for_server_id: true`) |
| `send_media` / `send_media_async` | `(&self, chat: ChatId, kind: MediaKind, data: Vec<u8>, options: &SendMediaOptions)` | `messages.send` |
| `edit` | `(&self, chat: ChatId, message: MessageId, text: &str, format: Format, entities: &[TextEntity]) -> Result<()>` | `messages.edit` |
| `edit_media` | `(&self, chat: ChatId, message: MessageId, options: &EditMediaOptions) -> Result<()>` | `messages.edit` |
| `set_display` | `(&self, chat: ChatId, message: MessageId, text: Option<&str>, format: Format) -> Result<()>` | `messages.set_display` |
| `delete` | `(&self, chat: ChatId, messages: &[MessageId], everyone: bool) -> Result<()>` | `messages.delete` |
| `react` / `react_custom` | `(&self, chat: ChatId, message: MessageId, emoji: &str)` / `custom_emoji: i64` | `messages.send` |
| `reactions` | `(&self, chat: ChatId, message: MessageId, limit: i64) -> Result<Value>` | `messages.read` |
| `forward` | `(&self, from: ChatId, to: ChatId, ids: &[MessageId], drop_author: bool, topic: Option<TopicId>) -> Result<()>` | `messages.send` |
| `history` | `(&self, chat: ChatId, limit: i64, before: Option<MessageId>, topic: Option<TopicId>) -> Result<Vec<MessageEvent>>` | `messages.history` |
| `search` | `(&self, chat: ChatId, query: &str, limit: i64) -> Result<Vec<MessageEvent>>` | `messages.history` |
| `get` | `(&self, chat: ChatId, message: MessageId) -> Result<MessageEvent>` | `messages.history` |
| `reply_chain` | `(&self, chat: ChatId, message: MessageId, limit: i64) -> Result<Vec<MessageEvent>>` | `messages.history` |
| `pinned` / `scheduled` | `(&self, chat: ChatId, ...)` → `Result<Vec<MessageEvent>>` | `messages.history` |
| `scheduled_delete` | `(&self, chat: ChatId, ids: &[MessageId]) -> Result<()>` | `messages.delete` |
| `pin` / `unpin` | `(&self, chat: ChatId, message: MessageId, ...)` | `chats.manage` |
| `send_poll` | `(&self, chat: ChatId, question: &str, options: &[&str], poll: &PollOptions) -> Result<Sent>` | `messages.send` |
| `outgoing_file` | `(&self, index: i64, thumbnail: bool) -> Result<MediaData>` | `media.read_outgoing` |

> **Tip**: Set `SendOptions { wait_for_server_id: true, ..Default::default() }` with `send_async(...)` when you need the real server `MessageId` immediately (e.g. to edit, react to, or delete the message you just sent).

### 2. `ctx.chats()` — Chats & Moderation

| Method | Signature | Permission |
|---|---|---|
| `list` | `(&self, limit: i64) -> Result<Vec<ChatInfo>>` | `chats.list` |
| `info` | `(&self, chat: ChatId) -> Result<ChatInfo>` | `chat.info` |
| `mark_read` | `(&self, chat: ChatId) -> Result<()>` | `chats.manage` |
| `action` | `(&self, chat: ChatId, kind: &str, topic: Option<TopicId>) -> Result<()>` | `chats.manage` |
| `members` / `admins` | `(&self, chat: ChatId, limit: i64, offset: i64) -> Result<Vec<MemberInfo>>` | `chat.info` |
| `ban` / `unban` | `(&self, chat: ChatId, user: UserId) -> Result<()>` | `chats.moderate` |
| `mute` | `(&self, chat: ChatId, seconds: i64, forever: bool) -> Result<()>` | `chats.manage` |
| `archive` / `pin` | `(&self, chat: ChatId, enabled: bool) -> Result<()>` | `chats.manage` |

### 3. `ctx.ui()` — Settings, Dialogs, Windows & Toasts

- `toast(&self, text: &str) -> Result<()>` / `toast_with(&self, text: &str, options: &ToastOptions) -> Result<()>` (`ui.toast`)
- `open_settings(&self) -> Result<()>` / `settings_page(&self, page: &Page) -> Result<()>` (`ui.settings_page`)
- `dialog(&self, page: &Page) -> Result<()>` / `close_dialog(&self) -> Result<()>` (`ui.dialog`)
- `window(&self, id: &str, page: &Page, mode: WindowMode) -> Result<()>` / `update_window(&self, id: &str, page: &Page) -> Result<()>` / `close_window(&self, id: &str) -> Result<()>` (`ui.dialog`)

### 4. `ctx.storage()` — Private Key-Value Store (`storage.private`)
- `get<T>(&self, key: &str) -> Result<Option<T>>`
- `get_raw(&self, key: &str) -> Result<Option<Value>>`
- `set<T>(&self, key: &str, value: &T) -> Result<()>`
- `delete(&self, key: &str) -> Result<()>`
- `keys(&self, prefix: &str, limit: i64) -> Result<Vec<String>>`
- `usage(&self) -> Result<StorageUsage>`

### 5. `ctx.sql()` — Private SQLite (`storage.sql`)
- `run(&self, sql: &str, params: Vec<Value>, limit: i64) -> Result<Rows>`
- `batch(&self, statements: &[SqlStatement]) -> Result<Vec<Rows>>`
- `usage(&self) -> Result<Value>`

### 6. `ctx.net()` — HTTP, TCP, UDP & WebSockets
- `fetch(&self, url: &str, options: &FetchOptions) -> Result<Response>` (`net.fetch`)
- `fetch_async(&self, url: &str, options: &FetchOptions) -> HostFuture<Response>` (`net.fetch`)
- `get_async(&self, url: &str) -> HostFuture<Response>` / `post_async(&self, url: &str, body: Vec<u8>) -> HostFuture<Response>` (`net.fetch`)
- `tcp(&self, host: &str, port: i64, tls: bool, timeout_ms: i64) -> Result<Socket>` (`net.tcp`)
- `udp(&self, host: &str, port: i64, timeout_ms: i64) -> Result<Socket>` (`net.udp`)
- `ws(&self, url: &str, headers: &[(String, String)], protocols: &[String], timeout_ms: i64) -> Result<WebSocket>` (`net.ws`)

`Socket` and `WebSocket` automatically close their host handles on `Drop`.

### 7. `ctx.timers()` — Timers & Delays (`timers`)
- `set(&self, id: &str, delay_ms: i64, repeat: bool) -> Result<()>`
- `clear(&self, id: &str) -> Result<bool>`
- `list(&self) -> Result<Vec<String>>`
- `sleep(&self, ms: i64) -> HostFuture<()>`

### 8. `ctx.account()` & 9. `ctx.stars()`
- `ctx.account().info() -> Result<AccountInfo>` (`account.info`) — `id`, `name`, `username`, `premium`
- `ctx.stars().balance() -> Result<i64>` (`stars.balance`)

### 10. `ctx.users()` & 11. `ctx.channels()`
- `ctx.users()`: `info(user)`, `resolve(username)`, `photo(user)` (`users.info`), `block(user)` / `unblock(user)` (`contacts.manage`)
- `ctx.channels()`: `info(channel)`, `resolve(username)`, `photo(channel)` (`chat.info`)

### 12. `ctx.contacts()` & 13. `ctx.folders()`
- `ctx.contacts()`: `list(limit)` (`contacts.list`), `add(user, first_name, last_name)` (`contacts.manage`)
- `ctx.folders()`: `list()` (`folders.list`), `add_chat(folder, chat)` / `remove_chat(folder, chat)` (`folders.manage`)

### 14. `ctx.composer()` — Message Input Drafts (`composer.draft`)
- `draft(&self, chat: ChatId) -> Result<String>`
- `set_draft(&self, chat: ChatId, text: &str, format: Format) -> Result<()>`
- `insert(&self, chat: ChatId, text: &str, format: Format) -> Result<()>`

### 15. `ctx.media()` & 16. `ctx.image()`
- `ctx.media()`: `get(chat, message, thumbnail)` / `get_async(...)` (`media.read` / `media.download`), `list(chat, kind, limit)` (`messages.history`)
- `ctx.image()` (`image.process`): `info(data)`, `resize(data, width, height, fit, format, quality)`, `convert(data, format, quality)`, `crop(data, rect, format, quality)`

### 17. `ctx.bots()` & 18. `ctx.stickers()`
- `ctx.bots()` (`bots.inline`): `inline_query_async(bot, chat, query, offset)`, `send_inline_result(chat, query_id, result_id, reply_to, topic)`, `press_button(chat, message, row, column)`
- `ctx.stickers()`: `send(chat, sticker, reply_to, topic)` (`messages.send`), `search(emoji, limit)` / `recent(limit)` (`messages.read`)

### 19. `ctx.settings()` & 20. `ctx.ghost()`
- `ctx.settings()`: `read() -> Result<AppSettings>` (`settings.read` — `language`, `theme`, `streamer_mode`), `set(&SettingsUpdate)` (`settings.write`)
- `ctx.ghost()` (`ghost.control`): `get() -> Result<GhostState>`, `set(enabled: bool)`

### 21. `ctx.notify()` & 22. `ctx.badges()`
- `ctx.notify()`: `show(title, text)` (`notifications`), `set_rules(&[NotifyRule])` (`notifications.suppress`)
- `ctx.badges()` (`ui.badges`): `set(user, &[BadgeItem])`, `clear()`

### 23. `ctx.clipboard()` (`clipboard`)
- `read() -> Result<String>`, `write(&self, text: &str) -> Result<()>`

### 24. `ctx.files()` — User-Selected File Dialogs (`fs.user_selected`)
- `pick(&self, title: &str, filter: &str) -> HostFuture<Option<PickedFile>>`
- `save(&self, name: &str, data: Vec<u8>) -> HostFuture<bool>`

### 25. `ctx.fs()` — Scoped Directory Access (`fs.folder`)
All operations are confined strictly inside the single folder chosen by the user at install time (path traversal and symlink escapes are rejected at the OS layer):
- `list(path, offset, limit)`, `stat(path)`, `read(path, offset, length)`
- `write(path, data, mode)` (`"replace"` | `"create"` | `"append"`), `mkdir(path)`, `remove(path)`, `rename(source, target)` (requires write mode granted)

### 26. `ctx.plugins()` — Inter-Plugin Messaging (`plugins.message`)
- `send<T: Serialize>(&self, to_plugin_id: &str, payload: &T) -> Result<()>`
- `peers(&self) -> Result<Vec<String>>` — returns IDs of other enabled plugins that accept messages.

---

Previous: **[← 5. Hooks & Custom Providers](hooks-and-providers.md)** · Next: **[7. Permissions, Networking & Security →](networking-and-security.md)**
