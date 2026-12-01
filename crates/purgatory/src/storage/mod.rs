//! The SQLite database: the same schema (and the same file format) as the
//! TypeScript purgatory, so an existing `--db` file keeps working.
//!
//! One connection behind a mutex; every call runs on the blocking pool.
//! Settings and transactions are read from the db on every request, never
//! cached: another process (the acceptance suite, a second purgatory) may
//! write the same file.

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension, params};

use crate::config::DbLocation;
use crate::time::now_secs;

mod transactions;
pub use transactions::*;

pub const SETUP_SQL: &str = include_str!("schema/db.sql");
pub const DROP_SQL: &str = include_str!("schema/drop.sql");

pub type StorageError = rusqlite::Error;
pub type Result<T> = std::result::Result<T, StorageError>;

/// Keys of the `MempoolState` table.
pub mod keys {
    pub const MIN_GAS_PRICE: &str = "min_gas_price";
    pub const AUTO_FORWARD: &str = "auto_forward";
    pub const REPLACEMENT_ENABLED: &str = "replacement_enabled";
    pub const MIN_REPLACEMENT_BUMP: &str = "min_replacement_bump";
    pub const CHAIN_IDENTITY: &str = "chain_identity";
}

#[derive(Clone)]
pub struct Storage {
    conn: Arc<Mutex<Connection>>,
}

impl Storage {
    pub fn open(location: &DbLocation) -> Result<Storage> {
        let conn = match location {
            DbLocation::Memory => Connection::open_in_memory()?,
            DbLocation::File(path) => open_file(path)?,
        };
        Ok(Storage {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Run `f` with the connection, off the async runtime.
    pub async fn with<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&mut Connection) -> Result<R> + Send + 'static,
        R: Send + 'static,
    {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut guard)
        })
        .await
        .unwrap_or_else(|e| std::panic::resume_unwind(e.into_panic()))
    }

    /// Create the tables, indexes and default settings if missing.
    pub async fn setup(&self) -> Result<()> {
        self.with(|c| c.execute_batch(SETUP_SQL)).await
    }

    /// Drop everything and set up again (held transactions, history and
    /// settings are lost), as `--reset-db` does.
    pub async fn reset(&self) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute_batch(DROP_SQL)?;
            tx.execute_batch(SETUP_SQL)?;
            tx.commit()
        })
        .await
    }

    pub async fn get_state(&self, key: &'static str) -> Result<Option<String>> {
        self.with(move |c| {
            c.query_row("SELECT value FROM MempoolState WHERE key = ?", [key], |r| {
                r.get(0)
            })
            .optional()
        })
        .await
    }

    pub async fn set_state(&self, key: &'static str, value: String) -> Result<()> {
        self.with(move |c| {
            c.execute(
                "INSERT OR REPLACE INTO MempoolState (key, value, updated_at) VALUES (?, ?, ?)",
                params![key, value, now_secs()],
            )?;
            Ok(())
        })
        .await
    }

    /// Set `key` to `value` only if it currently holds `expected`; true when
    /// this call changed it (an atomic claim across concurrent writers).
    pub async fn compare_and_set_state(
        &self,
        key: &'static str,
        expected: String,
        value: String,
    ) -> Result<bool> {
        self.with(move |c| {
            let changed = c.execute(
                "UPDATE MempoolState SET value = ?, updated_at = ? WHERE key = ? AND value = ?",
                params![value, now_secs(), key, expected],
            )?;
            Ok(changed > 0)
        })
        .await
    }
}

fn open_file(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    // WAL lets another connection (a test, a second purgatory) read while
    // this one writes.
    conn.pragma_update(None, "journal_mode", "WAL")?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn defaults(s: &Storage) -> Vec<(String, String)> {
        s.with(|c| {
            let mut stmt = c.prepare("SELECT key, value FROM MempoolState ORDER BY key")?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await
        .unwrap()
    }

    fn default_rows() -> Vec<(String, String)> {
        [
            ("auto_forward", "true"),
            ("min_gas_price", "0"),
            ("min_replacement_bump", "10"),
            ("replacement_enabled", "false"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    #[tokio::test]
    async fn setup_is_idempotent() {
        let s = Storage::open(&DbLocation::Memory).unwrap();
        s.setup().await.unwrap();
        s.set_state(keys::AUTO_FORWARD, "false".into())
            .await
            .unwrap();
        s.setup().await.unwrap();
        // a second setup keeps what is there
        assert_eq!(
            s.get_state(keys::AUTO_FORWARD).await.unwrap().as_deref(),
            Some("false")
        );
        assert_eq!(defaults(&s).await.len(), 4);
    }

    #[tokio::test]
    async fn reset_restores_defaults() {
        let s = Storage::open(&DbLocation::Memory).unwrap();
        s.setup().await.unwrap();
        s.set_state(keys::AUTO_FORWARD, "false".into())
            .await
            .unwrap();
        s.set_state(keys::CHAIN_IDENTITY, "1:0xabc".into())
            .await
            .unwrap();
        s.with(|c| {
            c.execute(
                "INSERT INTO PendingTransactions (hash, raw_tx, from_address, nonce, gas_limit, value, created_at) VALUES ('0x1', '0x', '0xa', 0, '21000', '0', 1)",
                [],
            )
        })
        .await
        .unwrap();
        s.reset().await.unwrap();
        assert_eq!(defaults(&s).await, default_rows());
        let count: i64 = s
            .with(|c| c.query_row("SELECT COUNT(*) FROM PendingTransactions", [], |r| r.get(0)))
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn compare_and_set() {
        let s = Storage::open(&DbLocation::Memory).unwrap();
        s.setup().await.unwrap();
        s.set_state(keys::CHAIN_IDENTITY, "a".into()).await.unwrap();
        assert!(
            !s.compare_and_set_state(keys::CHAIN_IDENTITY, "b".into(), "c".into())
                .await
                .unwrap()
        );
        assert!(
            s.compare_and_set_state(keys::CHAIN_IDENTITY, "a".into(), "c".into())
                .await
                .unwrap()
        );
        assert_eq!(
            s.get_state(keys::CHAIN_IDENTITY).await.unwrap().as_deref(),
            Some("c")
        );
    }

    // A db written by the TypeScript purgatory: the same SQL it ran (its
    // setup statements), a held transaction and changed settings, written
    // through a plain connection in rollback-journal mode as the TypeScript version (its SQLite client) left it.
    #[tokio::test]
    async fn reads_a_typescript_created_db() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ts.db");
        {
            let c = Connection::open(&path).unwrap();
            for statement in SETUP_SQL.split(';').filter(|s| !s.trim().is_empty()) {
                c.execute_batch(statement).unwrap();
            }
            c.execute_batch(
                "INSERT OR REPLACE INTO MempoolState (key, value, updated_at) VALUES ('auto_forward', 'false', 1700000000);
                 INSERT OR REPLACE INTO MempoolState (key, value, updated_at) VALUES ('chain_identity', '31337:0xabc', 1700000000);
                 INSERT INTO PendingTransactions (hash, raw_tx, from_address, to_address, nonce, gas_price, gas_limit, value, data, chain_id, tx_type, status, created_at)
                 VALUES ('0xh', '0xraw', '0xfrom', '0xto', 3, '1000000000', '21000', '1', NULL, 31337, 'legacy', 'pending', 1700000000);",
            )
            .unwrap();
        }
        let s = Storage::open(&DbLocation::File(path)).unwrap();
        s.setup().await.unwrap();
        assert_eq!(
            s.get_state(keys::AUTO_FORWARD).await.unwrap().as_deref(),
            Some("false")
        );
        assert_eq!(
            s.get_state(keys::CHAIN_IDENTITY).await.unwrap().as_deref(),
            Some("31337:0xabc")
        );
        let (hash, nonce, status): (String, i64, String) = s
            .with(|c| {
                c.query_row(
                    "SELECT hash, nonce, status FROM PendingTransactions",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
            })
            .await
            .unwrap();
        assert_eq!(
            (hash.as_str(), nonce, status.as_str()),
            ("0xh", 3, "pending")
        );
    }
}
