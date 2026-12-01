//! `PendingTransactions`: the same SQL as the TypeScript `MempoolStorage`.
//! Addresses are stored lowercase, wei amounts as decimal strings.

use alloy_primitives::U256;
use rusqlite::{Row, params};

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
fn parse_int(value: &str) -> Option<i64> {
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
