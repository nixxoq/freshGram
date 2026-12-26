use fgpl_cbor::Value;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::sync::Mutex;

#[derive(Clone, Debug, Default)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub changes: i64,
    pub last_id: i64,
    pub truncated: bool,
}

#[derive(Clone, Debug)]
pub struct SqlError {
    pub code: &'static str,
    pub message: String,
}

/// Hardened per-plugin SQLite database with authorizer restrictions and size quota.
pub struct Database {
    conn: Mutex<Connection>,
    quota_bytes: u64,
}

impl Database {
    pub fn open(path: &Path, quota_bytes: u64) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags).map_err(|e| e.to_string())?;
        let page_limit = (quota_bytes / 4096).max(64);
        let _ = conn.execute_batch(&format!(
            "PRAGMA journal_mode = WAL; PRAGMA max_page_count = {page_limit};"
        ));
        conn.authorizer(Some(authorize_sql));
        Ok(Self {
            conn: Mutex::new(conn),
            quota_bytes,
        })
    }

    pub fn run(&self, sql: &str, params: &[Value], limit: usize) -> Result<QueryResult, SqlError> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        run_one(&conn, sql, params, limit)
    }

    pub fn batch(
        &self,
        statements: &[(String, Vec<Value>)],
        limit: usize,
    ) -> Result<Vec<QueryResult>, SqlError> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction().map_err(|e| SqlError {
            code: "failed",
            message: e.to_string(),
        })?;
        let mut results = Vec::with_capacity(statements.len());
        for (sql, params) in statements {
            results.push(run_one(&tx, sql, params, limit)?);
        }
        tx.commit().map_err(|e| SqlError {
            code: "failed",
            message: e.to_string(),
        })?;
        Ok(results)
    }

    #[must_use]
    pub fn usage(&self) -> (u64, u64) {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let page_count: u64 = conn
            .query_row("SELECT page_count FROM pragma_page_count()", [], |r| {
                r.get(0)
            })
            .unwrap_or(0);
        let page_size: u64 = conn
            .query_row("SELECT page_size FROM pragma_page_size()", [], |r| r.get(0))
            .unwrap_or(4096);
        (page_count.saturating_mul(page_size), self.quota_bytes)
    }
}

fn authorize_sql(ctx: AuthContext<'_>) -> Authorization {
    match ctx.action {
        AuthAction::Attach { .. }
        | AuthAction::Detach { .. }
        | AuthAction::Pragma { .. }
        | AuthAction::Function {
            function_name: "load_extension",
        } => Authorization::Deny,
        _ => Authorization::Allow,
    }
}

fn run_one(
    conn: &Connection,
    sql: &str,
    params: &[Value],
    limit: usize,
) -> Result<QueryResult, SqlError> {
    let mut stmt = conn.prepare(sql).map_err(|e| SqlError {
        code: if e.to_string().contains("not authorized") {
            "denied"
        } else {
            "invalid"
        },
        message: e.to_string(),
    })?;
    let columns: Vec<String> = stmt
        .column_names()
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let sql_params: Vec<SqlValue> = params.iter().map(cbor_to_sql).collect();
    let mut rows = Vec::new();
    let mut truncated = false;

    if columns.is_empty() {
        let changes = stmt
            .execute(rusqlite::params_from_iter(sql_params))
            .map_err(|e| SqlError {
                code: if e.to_string().contains("full") {
                    "quota"
                } else {
                    "failed"
                },
                message: e.to_string(),
            })?;
        return Ok(QueryResult {
            columns,
            rows,
            changes: changes as i64,
            last_id: conn.last_insert_rowid(),
            truncated: false,
        });
    }

    let mut query_rows = stmt
        .query(rusqlite::params_from_iter(sql_params))
        .map_err(|e| SqlError {
            code: "failed",
            message: e.to_string(),
        })?;
    while let Some(row) = query_rows.next().map_err(|e| SqlError {
        code: "failed",
        message: e.to_string(),
    })? {
        if rows.len() >= limit {
            truncated = true;
            break;
        }
        let mut out = Vec::with_capacity(columns.len());
        for i in 0..columns.len() {
            let val = match row.get_ref_unwrap(i) {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => Value::Int(n),
                ValueRef::Real(f) => Value::Float(f),
                ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
                ValueRef::Blob(b) => Value::Bytes(b.to_vec()),
            };
            out.push(val);
        }
        rows.push(out);
    }
    Ok(QueryResult {
        columns,
        rows,
        changes: 0,
        last_id: conn.last_insert_rowid(),
        truncated,
    })
}

fn cbor_to_sql(v: &Value) -> SqlValue {
    match v {
        Value::Null => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(i64::from(*b)),
        Value::Int(n) => SqlValue::Integer(*n),
        Value::Float(f) => SqlValue::Real(*f),
        Value::Text(s) => SqlValue::Text(s.clone()),
        Value::Bytes(b) => SqlValue::Blob(b.clone()),
        Value::Array(_) | Value::Map(_) => SqlValue::Blob(fgpl_cbor::encode(v)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_queries_and_blocks_attach_pragma() {
        let path = std::env::temp_dir().join(format!("fgpl_db_test_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Database::open(&path, 1 << 20).unwrap();
        db.run("CREATE TABLE kv (k TEXT PRIMARY KEY, v INTEGER)", &[], 10)
            .unwrap();
        db.run(
            "INSERT INTO kv VALUES (?1, ?2)",
            &[Value::Text("a".to_string()), Value::Int(42)],
            10,
        )
        .unwrap();
        let res = db.run("SELECT k, v FROM kv", &[], 10).unwrap();
        assert_eq!(res.rows.len(), 1);
        assert_eq!(res.rows[0][1], Value::Int(42));
        assert!(
            db.run("ATTACH DATABASE ':memory:' AS other", &[], 10)
                .is_err()
        );
        assert!(db.run("PRAGMA journal_mode", &[], 10).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
