//! `PendingTransactions`: the same SQL as the TypeScript `MempoolStorage`.
//! Addresses are stored lowercase, wei amounts as decimal strings.

use alloy_primitives::U256;
use rusqlite::{OptionalExtension, Row, params};

use super::{Result, Storage, keys};
use crate::time::now_secs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending,
    Forwarded,
    Dropped,
    Replaced,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Pending => "pending",
            Status::Forwarded => "forwarded",
            Status::Dropped => "dropped",
            Status::Replaced => "replaced",
        }
    }

    pub fn parse(value: &str) -> Option<Status> {
        Some(match value {
            "pending" => Status::Pending,
            "forwarded" => Status::Forwarded,
            "dropped" => Status::Dropped,
            "replaced" => Status::Replaced,
            _ => return None,
        })
    }
}

/// A row of `PendingTransactions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingTransaction {
    pub hash: String,
    pub raw_tx: String,
    pub from: String,
    pub to: Option<String>,
    pub nonce: i64,
    pub gas_price: Option<U256>,
    pub max_fee_per_gas: Option<U256>,
    pub max_priority_fee_per_gas: Option<U256>,
    pub gas_limit: U256,
    pub value: U256,
    pub data: Option<String>,
    pub chain_id: Option<i64>,
    pub tx_type: String,
    /// as stored (`pending`, `forwarded`, `dropped`, `replaced`)
    pub status: String,
    pub created_at: i64,
    pub forwarded_at: Option<i64>,
    pub dropped_at: Option<i64>,
    pub drop_reason: Option<String>,
    pub deleted_at: Option<i64>,
}

impl PendingTransaction {
    /// `maxFeePerGas`, else `gasPrice`, else 0 (the price a replacement must
    /// beat).
    pub fn replacement_price(&self) -> U256 {
        self.max_fee_per_gas
            .or(self.gas_price)
            .unwrap_or(U256::ZERO)
    }

    pub fn is_pending(&self) -> bool {
        self.status == "pending"
    }
}

/// Criteria of `get_pending_transactions` / `get_transaction_history`.
#[derive(Debug, Clone, Default)]
pub struct TransactionFilter {
    pub status: Option<String>,
    pub from: Option<String>,
    pub min_gas_price: Option<U256>,
    pub max_gas_price: Option<U256>,
    /// 0 means no limit
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub include_hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MempoolStats {
    pub total_pending: i64,
    pub total_forwarded: i64,
    /// dropped + replaced
    pub total_dropped: i64,
    pub oldest_pending: Option<i64>,
    pub unique_senders: i64,
}

/// What `add_transaction` stores (status `pending`, `created_at` now).
#[derive(Debug, Clone)]
pub struct NewTransaction {
    pub hash: String,
    pub raw_tx: String,
    pub from: String,
    pub to: Option<String>,
    pub nonce: u64,
    pub gas_price: Option<U256>,
    pub max_fee_per_gas: Option<U256>,
    pub max_priority_fee_per_gas: Option<U256>,
    pub gas_limit: U256,
    pub value: U256,
    pub data: Option<String>,
    pub chain_id: Option<u64>,
    pub tx_type: &'static str,
}

/// A wei amount as stored: a decimal string, NULL or empty meaning absent.
fn wei(value: Option<String>) -> Option<U256> {
    value
        .filter(|v| !v.is_empty())
        .map(|v| v.parse::<U256>().unwrap_or(U256::ZERO))
}

pub(crate) fn row_to_transaction(row: &Row) -> rusqlite::Result<PendingTransaction> {
    Ok(PendingTransaction {
        hash: row.get("hash")?,
        raw_tx: row.get("raw_tx")?,
        from: row.get("from_address")?,
        to: row.get("to_address")?,
        nonce: row.get("nonce")?,
        gas_price: wei(row.get("gas_price")?),
        max_fee_per_gas: wei(row.get("max_fee_per_gas")?),
        max_priority_fee_per_gas: wei(row.get("max_priority_fee_per_gas")?),
        gas_limit: wei(row.get("gas_limit")?).unwrap_or(U256::ZERO),
        value: wei(row.get("value")?).unwrap_or(U256::ZERO),
        data: row.get("data")?,
        chain_id: row.get("chain_id")?,
        tx_type: row
            .get::<_, Option<String>>("tx_type")?
            .unwrap_or_else(|| "legacy".into()),
        status: row
            .get::<_, Option<String>>("status")?
            .unwrap_or_else(|| "pending".into()),
        created_at: row.get("created_at")?,
        forwarded_at: row.get("forwarded_at")?,
        dropped_at: row.get("dropped_at")?,
        drop_reason: row.get("drop_reason")?,
        deleted_at: row.get("deleted_at")?,
    })
}

/// JavaScript `parseInt(value, 10)` for the stored bump percentage.
pub fn parse_int(value: &str) -> Option<i64> {
    let s = value.trim_start();
    let (sign, digits) = match s.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse::<i64>().ok().map(|n| sign * n)
}

impl Storage {
    /// Insert a pending transaction. Resubmitting a known hash revives it:
    /// back to pending and visible, drop/forward metadata cleared.
    pub async fn add_transaction(&self, tx: NewTransaction) -> Result<()> {
        self.with(move |c| {
            c.execute(
                "INSERT INTO PendingTransactions
                  (hash, raw_tx, from_address, to_address, nonce, gas_price,
                   max_fee_per_gas, max_priority_fee_per_gas, gas_limit, value, data,
                   chain_id, tx_type, status, created_at)
                  VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'pending', ?)
                  ON CONFLICT(hash) DO UPDATE SET
                   status = 'pending',
                   deleted_at = NULL,
                   dropped_at = NULL,
                   drop_reason = NULL,
                   forwarded_at = NULL,
                   created_at = excluded.created_at",
                params![
                    tx.hash,
                    tx.raw_tx,
                    tx.from.to_lowercase(),
                    tx.to.map(|t| t.to_lowercase()),
                    tx.nonce as i64,
                    tx.gas_price.map(|v| v.to_string()),
                    tx.max_fee_per_gas.map(|v| v.to_string()),
                    tx.max_priority_fee_per_gas.map(|v| v.to_string()),
                    tx.gas_limit.to_string(),
                    tx.value.to_string(),
                    tx.data,
                    tx.chain_id.map(|v| v as i64),
                    tx.tx_type,
                    now_secs(),
                ],
            )?;
            Ok(())
        })
        .await
    }

    /// A transaction by hash; hidden ones only with `include_hidden`.
    pub async fn get_transaction(
        &self,
        hash: &str,
        include_hidden: bool,
    ) -> Result<Option<PendingTransaction>> {
        let hash = hash.to_string();
        self.with(move |c| {
            let mut sql = String::from("SELECT * FROM PendingTransactions WHERE hash = ?");
            if !include_hidden {
                sql.push_str(" AND deleted_at IS NULL");
            }
            let mut stmt = c.prepare(&sql)?;
            let mut rows = stmt.query_map([hash], row_to_transaction)?;
            rows.next().transpose()
        })
        .await
    }

    /// The pending, visible transactions of a sender, by nonce.
    pub async fn get_transactions_by_sender(
        &self,
        address: &str,
    ) -> Result<Vec<PendingTransaction>> {
        let address = address.to_lowercase();
        self.with(move |c| {
            let mut stmt = c.prepare(
                "SELECT * FROM PendingTransactions WHERE from_address = ? AND status = 'pending' AND deleted_at IS NULL ORDER BY nonce ASC",
            )?;
            stmt.query_map([address], row_to_transaction)?.collect()
        })
        .await
    }

    pub async fn update_status(
        &self,
        hash: &str,
        status: Status,
        reason: Option<String>,
    ) -> Result<()> {
        let hash = hash.to_string();
        self.with(move |c| {
            let now = now_secs();
            match status {
                Status::Forwarded => c.execute(
                    "UPDATE PendingTransactions SET status = ?, forwarded_at = ? WHERE hash = ?",
                    params![status.as_str(), now, hash],
                )?,
                Status::Dropped | Status::Replaced => c.execute(
                    "UPDATE PendingTransactions SET status = ?, dropped_at = ?, drop_reason = ? WHERE hash = ?",
                    params![status.as_str(), now, reason, hash],
                )?,
                Status::Pending => c.execute(
                    "UPDATE PendingTransactions SET status = ? WHERE hash = ?",
                    params![status.as_str(), hash],
                )?,
            };
            Ok(())
        })
        .await
    }

    /// Hide a transaction (soft delete: kept, marked hidden).
    pub async fn hide_transaction(&self, hash: &str) -> Result<()> {
        let hash = hash.to_string();
        self.with(move |c| {
            c.execute(
                "UPDATE PendingTransactions SET deleted_at = ? WHERE hash = ?",
                params![now_secs(), hash],
            )?;
            Ok(())
        })
        .await
    }

    /// Show a hidden transaction again.
    pub async fn restore_transaction(&self, hash: &str) -> Result<()> {
        let hash = hash.to_string();
        self.with(move |c| {
            c.execute(
                "UPDATE PendingTransactions SET deleted_at = NULL WHERE hash = ?",
                [hash],
            )?;
            Ok(())
        })
        .await
    }

    /// Hidden transactions, most recently hidden first, optionally of one
    /// sender.
    pub async fn get_hidden_transactions(
        &self,
        address: Option<String>,
    ) -> Result<Vec<PendingTransaction>> {
        self.with(move |c| {
            let mut sql =
                String::from("SELECT * FROM PendingTransactions WHERE deleted_at IS NOT NULL");
            let mut params: Vec<String> = vec![];
            if let Some(address) = address.filter(|a| !a.is_empty()) {
                sql.push_str(" AND from_address = ?");
                params.push(address.to_lowercase());
            }
            sql.push_str(" ORDER BY deleted_at DESC");
            let mut stmt = c.prepare(&sql)?;
            stmt.query_map(rusqlite::params_from_iter(params), row_to_transaction)?
                .collect()
        })
        .await
    }

    /// Pending transactions (status `pending` unless the filter names one),
    /// oldest first.
    pub async fn get_pending_transactions(
        &self,
        filter: TransactionFilter,
    ) -> Result<Vec<PendingTransaction>> {
        self.query_transactions(filter, true).await
    }

    /// Every status unless the filter names one, oldest first.
    pub async fn get_transaction_history(
        &self,
        filter: TransactionFilter,
    ) -> Result<Vec<PendingTransaction>> {
        self.query_transactions(filter, false).await
    }

    async fn query_transactions(
        &self,
        filter: TransactionFilter,
        default_to_pending: bool,
    ) -> Result<Vec<PendingTransaction>> {
        self.with(move |c| {
            let mut sql = String::from("SELECT * FROM PendingTransactions WHERE 1=1");
            let mut params: Vec<rusqlite::types::Value> = vec![];
            if let Some(status) = filter.status.filter(|s| !s.is_empty()) {
                sql.push_str(" AND status = ?");
                params.push(status.into());
            } else if default_to_pending {
                sql.push_str(" AND status = 'pending'");
            }
            // hidden transactions are left out unless asked for
            if !filter.include_hidden {
                sql.push_str(" AND deleted_at IS NULL");
            }
            if let Some(from) = filter.from.filter(|f| !f.is_empty()) {
                sql.push_str(" AND from_address = ?");
                params.push(from.to_lowercase().into());
            }
            // effective gas price compared as a 64-bit INTEGER, as TypeScript
            if let Some(min) = filter.min_gas_price {
                sql.push_str(
                    r#" AND CAST(COALESCE(gas_price, max_fee_per_gas, "0") AS INTEGER) >= CAST(? AS INTEGER)"#,
                );
                params.push(min.to_string().into());
            }
            if let Some(max) = filter.max_gas_price {
                sql.push_str(
                    r#" AND CAST(COALESCE(gas_price, max_fee_per_gas, "0") AS INTEGER) <= CAST(? AS INTEGER)"#,
                );
                params.push(max.to_string().into());
            }
            sql.push_str(" ORDER BY created_at ASC");
            let limit = filter.limit.filter(|l| *l != 0);
            let offset = filter.offset.filter(|o| *o != 0);
            if let Some(limit) = limit {
                sql.push_str(" LIMIT ?");
                params.push(limit.into());
            } else if offset.is_some() {
                // OFFSET requires LIMIT in SQLite; -1 means unlimited
                sql.push_str(" LIMIT -1");
            }
            if let Some(offset) = offset {
                sql.push_str(" OFFSET ?");
                params.push(offset.into());
            }
            let mut stmt = c.prepare(&sql)?;
            stmt.query_map(rusqlite::params_from_iter(params), row_to_transaction)?
                .collect()
        })
        .await
    }

    pub async fn remove_transaction(&self, hash: &str) -> Result<()> {
        let hash = hash.to_string();
        self.with(move |c| {
            c.execute("DELETE FROM PendingTransactions WHERE hash = ?", [hash])?;
            Ok(())
        })
        .await
    }

    /// Delete every pending transaction (hidden ones included); history stays.
    pub async fn clear_pending(&self) -> Result<()> {
        self.with(|c| {
            c.execute(
                "DELETE FROM PendingTransactions WHERE status = 'pending'",
                [],
            )?;
            Ok(())
        })
        .await
    }

    /// Counts by status (hidden transactions included).
    pub async fn get_stats(&self) -> Result<MempoolStats> {
        self.with(|c| {
            let mut by_status = std::collections::HashMap::<String, i64>::new();
            let mut stmt =
                c.prepare("SELECT status, COUNT(*) as count FROM PendingTransactions GROUP BY status")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (status, count) = row?;
                if let Some(status) = status {
                    by_status.insert(status, count);
                }
            }
            let oldest_pending: Option<i64> = c
                .query_row(
                    "SELECT created_at FROM PendingTransactions WHERE status = 'pending' ORDER BY created_at ASC LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            let unique_senders: i64 = c.query_row(
                "SELECT COUNT(DISTINCT from_address) as count FROM PendingTransactions WHERE status = 'pending'",
                [],
                |r| r.get(0),
            )?;
            let get = |k: &str| by_status.get(k).copied().unwrap_or(0);
            Ok(MempoolStats {
                total_pending: get("pending"),
                total_forwarded: get("forwarded"),
                total_dropped: get("dropped") + get("replaced"),
                oldest_pending,
                unique_senders,
            })
        })
        .await
    }

    /// Pending transactions sharing a sender and nonce, keyed
    /// `<from>:<nonce>`.
    pub async fn get_nonce_conflicts(
        &self,
    ) -> Result<std::collections::BTreeMap<String, Vec<String>>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT from_address, nonce, GROUP_CONCAT(hash) as hashes
                 FROM PendingTransactions
                 WHERE status = 'pending'
                 GROUP BY from_address, nonce
                 HAVING COUNT(*) > 1",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            let mut conflicts = std::collections::BTreeMap::new();
            for row in rows {
                let (from, nonce, hashes) = row?;
                conflicts.insert(
                    format!("{from}:{nonce}"),
                    hashes.split(',').map(str::to_string).collect(),
                );
            }
            Ok(conflicts)
        })
        .await
    }

    // === settings ===

    pub async fn get_min_gas_price(&self) -> Result<U256> {
        Ok(self
            .get_state(keys::MIN_GAS_PRICE)
            .await?
            .and_then(|v| v.parse::<U256>().ok())
            .unwrap_or(U256::ZERO))
    }

    pub async fn set_min_gas_price(&self, price: U256) -> Result<()> {
        self.set_state(keys::MIN_GAS_PRICE, price.to_string()).await
    }

    /// On unless explicitly `false`.
    pub async fn is_auto_forward(&self) -> Result<bool> {
        Ok(self.get_state(keys::AUTO_FORWARD).await?.as_deref() != Some("false"))
    }

    pub async fn set_auto_forward(&self, enabled: bool) -> Result<()> {
        self.set_state(keys::AUTO_FORWARD, enabled.to_string())
            .await
    }

    /// Off unless explicitly `true`.
    pub async fn is_replacement_enabled(&self) -> Result<bool> {
        Ok(self.get_state(keys::REPLACEMENT_ENABLED).await?.as_deref() == Some("true"))
    }

    pub async fn set_replacement_enabled(&self, enabled: bool) -> Result<()> {
        self.set_state(keys::REPLACEMENT_ENABLED, enabled.to_string())
            .await
    }

    /// The stored percentage, parsed as JavaScript's `parseInt` (default 10).
    pub async fn get_min_replacement_bump(&self) -> Result<i64> {
        let value = self.get_state(keys::MIN_REPLACEMENT_BUMP).await?;
        Ok(parse_int(value.as_deref().unwrap_or("10")).unwrap_or(10))
    }

    /// Stored as given (a JSON number, e.g. `10` or `12.5`).
    pub async fn set_min_replacement_bump(&self, percent: String) -> Result<()> {
        self.set_state(keys::MIN_REPLACEMENT_BUMP, percent).await
    }
}

#[cfg(test)]
pub(crate) mod tests;
