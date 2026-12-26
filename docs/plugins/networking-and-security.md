# 7. Permissions, Networking & Security

freshGram treats every plugin as untrusted third-party code by default. Understanding the permission model and sandbox limits helps you request the smallest safe permission set — making users much more likely to trust and install your plugin.

---

## Permission Model & Danger Tiers

During installation, freshGram displays every requested permission grouped by **Required** vs **Optional** alongside its danger tier and combined risk warnings.

### High-Danger Permissions

| Permission | Grants |
|---|---|
| `messages.send` | Send messages, reactions, polls, stickers, and forwards in the user's name. |
| `messages.edit` | Edit existing messages sent by the user. |
| `messages.delete` | Delete messages (including scheduled messages). |
| `messages.transform_outgoing` | Inspect, edit, or cancel messages before they are sent. |
| `messages.transform_incoming` | Rewrite, hide, or silence incoming messages. |
| `messages.read_deleted` | Read deleted messages saved by freshGram/AyuGram. |
| `chats.moderate` | Ban or unban members in groups/channels. |
| `net.fetch` *(unscoped / `*`)* | Make HTTPS requests to arbitrary hosts. |
| `net.ws` *(unscoped / `*`)* | Open WebSocket connections to arbitrary hosts. |
| `net.tcp` / `net.udp` | Open direct raw TCP or UDP sockets. |
| `net.local` | Connect to services running on `localhost` / loopback ports. |
| `fs.folder` | Read (or read/write) a user-chosen local directory. |
| `clipboard` | Read and write the system clipboard. |

### Medium-Danger Permissions

| Permission | Grants |
|---|---|
| `messages.read` | Receive live `message.new` / `message.edit` / `message.pinned` events and read reactions. |
| `messages.history` | Read past chat history, pinned/scheduled messages, reply chains, and search history. |
| `media.read` / `media.download` / `media.read_outgoing` | Read cached media, download uncached media, or inspect outgoing attachments. |
| `net.fetch` / `net.ws` *(host-scoped)* | HTTPS / WebSocket limited to specific hostnames. |
| `fs.user_selected` | Prompt the user with a native Open File or Save File dialog. |
| `chats.manage` | Pin/unpin messages, mark read, mute, archive, pin chats, send typing actions. |
| `contacts.manage` / `folders.manage` | Add contacts, block/unblock users, edit chat folders. |
| `settings.write` / `ghost.control` | Modify app theme/streamer mode or toggle ghost mode. |
| `ai.provide` / `transcribe.provide` | Act as an AI or voice transcription provider (receives selected prompts/audio). |
| `plugins.message` | Exchange messages with other installed plugins. |

### Low-Danger Permissions

| Permission | Grants |
|---|---|
| `account.info` / `stars.balance` | Read current account ID/name/username/premium status or Stars balance. |
| `app.activity` | Receive `app.focus`, `app.blur`, and throttled `app.activity` input events. |
| `bots.inline` | Query inline bots, send inline results, press inline buttons. |
| `calls.activity` / `stories.read` / `users.presence` | Read call lifecycle, stories, or online presence events. |
| `chat.info` / `chats.list` / `chats.active` / `chats.activity` | Read chat metadata/members, chat list, active open chat, or typing/read/member events. |
| `composer.draft` | Read, set, or insert into the chat message input draft. |
| `contacts.list` / `folders.list` / `users.info` | Read contacts, chat folders, or user profiles. |
| `image.process` | Resize, crop, convert, and inspect image buffers inside the host. |
| `messages.ids` | Wait for server message IDs after sending (`wait_for_server_id: true`). |
| `messages.set_display` | Override how a message is displayed locally without editing it on the server. |
| `notifications` / `notifications.suppress` | Show desktop notifications or register notification suppression rules. |
| `settings.read` | Read language, theme (`light`/`dark`), and streamer mode state. |
| `storage.private` / `storage.sql` | Private CBOR KV store and private SQLite database. |
| `timers` | Register one-shot or repeating timers and async sleeps. |
| `translate.provide` | Act as a translation provider. |
| `ui.command` / `ui.menu` / `ui.settings_page` / `ui.dialog` / `ui.toast` / `ui.badges` / `ui.link` | Register commands, context menus, settings UI, dialogs/windows, toasts, badges, and deep links. |

### Combined Risk Warnings

freshGram automatically warns users when sensitive combinations are requested — for example, combining any network permission (`net.fetch`, `net.ws`, `net.tcp`, `net.udp`) with any data-reading permission (`messages.read`, `messages.history`, `media.read`, `contacts.list`, `account.info`) surfaces:
> *"Can read your Telegram data and send it over the network."*

Request only what you need, and move nice-to-have features (like `messages.send` for sharing reports or `fs.user_selected` for exporting files) into `permissions.optional`.

---

## Hard Privacy Boundaries (Cannot Be Bypassed)

Even if a plugin has every permission granted, the broker unconditionally enforces:

1. **Telegram Service Chat (`777000`) is invisible**: Login codes and Telegram security alerts are never delivered in events, history, chats list, or hooks, and plugins cannot send to or read chat `777000`.
2. **Secret Chats are invisible**: End-to-end encrypted secret chats are excluded from all events, queries, and hooks.
3. **Per-chat scope**: If the user restricts your plugin to specific chats at install time, events and API calls for any other chat are silently filtered or rejected with `ErrorKind::Denied`.
4. **Streamer Mode**: When Streamer Mode is active, rich `peer:<id>` avatars are withheld automatically.

---

## Network & SSRF Policy

- `net.fetch` and `net.ws` block loopback (`127.0.0.0/8`, `::1`), RFC 1918 private LANs (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`), link-local / cloud metadata (`169.254.0.0/16`, `fe80::/10`), and carrier-grade NAT (`100.64.0.0/10`) by default.
- HTTP redirects are re-checked against the same SSRF policy on every hop.
- Users can also globally block HTTPS, TCP, or UDP for all plugins or route plugin traffic through a dedicated proxy in **Settings → freshGram → Plugins → Network**.

---

## OS Sandbox & Resource Isolation

Every plugin runs inside its own `fgpl_plugin_host` child process launched from a verified, read-only executable handle:

- **Linux**: Sealed `memfd` execution (`/proc/self/fd/<N>`), Landlock filesystem restriction (zero filesystem access), seccomp-bpf syscall allowlist (`Seccomp: 2`), `PR_SET_NO_NEW_PRIVS=1`, `PR_SET_DUMPABLE=0`, cleared environment variables, and `RLIMIT_AS` / `RLIMIT_NOFILE` / `RLIMIT_NPROC=0`.
- **Windows**: AppContainer low-privilege token + Job Object memory/process limits.
- **macOS**: Seatbelt sandbox profile denying filesystem, network, and subprocess creation.
- **Wasmtime 30**: `memory_init_cow(false)` (avoids blocked `memfd_create` under seccomp), memory capped to `memory_mb`, and epoch/fuel interruption for infinite loops.

If a plugin panics, traps, spins forever, or hits its memory ceiling, `fgpl-core` immediately reaps the child process (preventing leaked sockets, PIDs, or memory), records the failure in Settings, and cleanly spawns a fresh worker on the next interaction.

---

Previous: **[← 6. Host API Reference](api-reference.md)** · Next: **[8. CLI (`fgpl_tool`), Testing & Troubleshooting →](cli-and-testing.md)**
