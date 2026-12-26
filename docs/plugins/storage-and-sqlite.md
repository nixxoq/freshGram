# 4. Storage & Local SQLite

freshGram gives every plugin two private, isolated persistence mechanisms — both scoped exclusively to your plugin ID and stored inside freshGram's profile directory (`tdata/plugins/store/data/<plugin_id>/`):

1. **Private Key-Value Storage (`storage.private`)** — CBOR-encoded key/value store (`storage.cbor`). Ideal for settings, flags, caches, and small structs.
2. **Private SQLite Database (`storage.sql`)** — full relational SQLite database (`plugin.sqlite`). Ideal for time-series analytics, indexed message logs, aggregations, filtering, and anything that grows over time.

Both share the `storage_mb` quota declared in `Cargo.toml` (default `10` MiB) and are automatically preserved when a user upgrades your plugin to a newer version.

---

## Private Key-Value Storage (`storage.private`)

### Option A: Typed `#[derive(Storage)]` Slots (Recommended)

Declare a schema struct with `#[derive(Storage)]` and `#[key("...")]` attributes:

```rust
use freshgram::{Context, Result, Storage};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SummaryCache {
    pub total_messages: u64,
    pub last_chat: i64,
}

#[derive(Storage)]
pub struct Store {
    #[key("summary", default)]
    pub summary: SummaryCache,

    #[key("last_version", default = "0.0.0")]
    pub last_version: String,
}
```

Each field generates a static accessor returning `StorageSlot<'ctx, T>`:

```rust
// Read with fallback to Default (or the `default = ...` expression)
let summary = Store::summary(ctx).get()?;

// Read as Option<T> (None when key does not exist)
let maybe: Option<SummaryCache> = Store::summary(ctx).get_opt()?;

// Overwrite
Store::summary(ctx).set(&summary)?;

// Read-modify-write helper
let updated = Store::summary(ctx).update(|s| {
    s.total_messages += 1;
})?;

// Remove key
Store::summary(ctx).delete()?;
```

### Option B: Direct `ctx.storage()` Calls

Use `ctx.storage()` when keys are dynamic (e.g. per-chat prefixes):

```rust
let key = format!("note:{}", chat_id.0);
ctx.storage().set(&key, &"Remember to follow up")?;

let value: Option<String> = ctx.storage().get(&key)?;
let raw: Option<freshgram::Value> = ctx.storage().get_raw(&key)?;
let keys: Vec<String> = ctx.storage().keys("note:", 100)?;
ctx.storage().delete(&key)?;

let usage = ctx.storage().usage()?;
ctx.log(&format!("KV: {} bytes across {} keys", usage.bytes, usage.keys))?;
```

---

## Private SQLite Database (`storage.sql`)

Require `"storage.sql"` in `Cargo.toml` to unlock `ctx.sql()`. Unlike storing JSON blobs in KV, SQLite gives you ACID transactions, composite primary keys, indexes, `GROUP BY` aggregations, and bounded memory usage.

### Initializing Your Schema in `#[on_init]`

Always use `CREATE TABLE IF NOT EXISTS` inside `ctx.sql().batch(...)` so startup is idempotent and atomic:

```rust
use freshgram::api::SqlStatement;
use freshgram::{Context, Result, Value};

fn ensure_schema(ctx: &Context) -> Result<()> {
    ctx.sql().batch(&[
        SqlStatement {
            sql: "CREATE TABLE IF NOT EXISTS daily_stats (
                    day TEXT NOT NULL,
                    chat_id INTEGER NOT NULL,
                    active_ms INTEGER NOT NULL DEFAULT 0,
                    idle_ms INTEGER NOT NULL DEFAULT 0,
                    PRIMARY KEY (day, chat_id)
                  )".to_string(),
            params: Vec::new(),
        },
        SqlStatement {
            sql: "CREATE INDEX IF NOT EXISTS idx_daily_stats_day
                  ON daily_stats (day)".to_string(),
            params: Vec::new(),
        },
    ])?;
    Ok(())
}
```

### Parameterized Queries (`ctx.sql().run`)

Always pass user/Telegram values via `?` placeholders as `Vec<Value>` — never interpolate strings into SQL:

```rust
// Upsert
ctx.sql().run(
    "INSERT INTO daily_stats (day, chat_id, active_ms, idle_ms)
     VALUES (?, ?, ?, ?)
     ON CONFLICT (day, chat_id) DO UPDATE SET
       active_ms = active_ms + excluded.active_ms,
       idle_ms = idle_ms + excluded.idle_ms",
    vec![
        Value::from("2026-12-19"),
        Value::Int(chat_id.0),
        Value::Int(15_000),
        Value::Int(0),
    ],
    1, // row limit for returned rows
)?;

// Query rows
let result = ctx.sql().run(
    "SELECT chat_id, SUM(active_ms) AS total
     FROM daily_stats
     WHERE day >= ?
     GROUP BY chat_id
     ORDER BY total DESC",
    vec![Value::from("2026-12-12")],
    50, // max rows returned
)?;

for row in &result.rows {
    let cid = row.first().and_then(Value::as_i64).unwrap_or(0);
    let total_ms = row.get(1).and_then(Value::as_i64).unwrap_or(0);
    // ...
}
```

`Rows` contains:
- `columns: Vec<String>` — column names from the `SELECT` projection.
- `rows: Vec<Vec<Value>>` — each row is a `Vec<Value>` (`Null`, `Int`, `Float`, `Text`, `Bytes`).
- `changed: i64` — number of rows inserted/updated/deleted.
- `last_insert_id: i64` — `sqlite3_last_insert_rowid()`.

### Atomic Batches (`ctx.sql().batch`)

`batch(&[SqlStatement])` executes all statements inside a single transaction. If any statement fails, the entire batch rolls back. Use `batch` for schema migrations, flushing periodic counters across multiple tables, and full resets (`DELETE FROM ...`).

### SQLite Security Authorizer

For security, freshGram installs a SQLite authorizer on every plugin database connection. The following operations are **blocked** and return `ErrorKind::Denied`:

- `ATTACH DATABASE` / `DETACH DATABASE` (prevents reading or writing files outside your plugin's `plugin.sqlite`)
- `PRAGMA` statements (prevents tampering with WAL/journal/temp-store paths or memory limits)
- `LOAD_EXTENSION`

Ordinary DDL/DML (`CREATE TABLE`, `CREATE INDEX`, `ALTER TABLE`, `SELECT`, `INSERT`, `UPDATE`, `DELETE`, `UPSERT`, CTEs, window functions, `VACUUM`-free deletes) work normally.

---

## Quotas, Retention & Performance Tips

1. **Avoid per-keystroke disk writes**: Accumulate counters in memory on your plugin struct and flush to SQLite on a periodic timer (e.g. every 15 seconds via `ctx.timers().set("tick", 15_000, true)`) plus on `#[on_chat_opened]` and `#[on_app_blur]`.
2. **Prune old rows**: Delete rows older than a configurable retention window (e.g. 90 days) in `#[on_init]` so `plugin.sqlite` stays fast and well inside `storage_mb`.
3. **Check usage**: Call `ctx.storage().usage()` or `ctx.sql().usage()` to inspect current storage consumption.
4. **Never store huge arrays in a single KV key**: Every `storage.set` serializes and rewrites the whole value; use SQLite whenever a collection can exceed a few hundred items.

---

Previous: **[← 3. Native Telegram UI & Windows](ui-and-windows.md)** · Next: **[5. Hooks & Custom Providers →](hooks-and-providers.md)**
