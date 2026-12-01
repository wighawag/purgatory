//! The local mempool: what happens to an `eth_sendRawTransaction`, and the
//! operations on held transactions.

pub mod decoder;
pub mod filters;

use std::sync::atomic::{AtomicBool, Ordering};

use alloy_primitives::U256;
use serde_json::{Value, json};

use crate::chain::{ChainIdentity, ChainIdentityGuard};
use crate::rpc::{RpcReply, error_value, result_value};
use crate::storage::{
    NewTransaction, PendingTransaction, Status, Storage, StorageError, TransactionFilter,
};
use crate::upstream::{Forwarded, Unavailable, Upstream};
use decoder::{decode_raw_transaction, validate_transaction};
use filters::{FilterContext, FilterResult, apply_filters};

/// The mempool settings, read from the db on every request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MempoolSettings {
    pub min_gas_price: U256,
    pub auto_forward: bool,
    pub replacement_enabled: bool,
    pub min_replacement_bump: i64,
}

/// Mempool operations for one request, against one upstream.
pub struct MempoolManager<'a> {
    pub storage: &'a Storage,
    pub upstream: &'a Upstream,
    pub target_url: &'a str,
    /// When given, nothing is accepted or forwarded unless the db belongs to
    /// the upstream's chain.
    pub chain_identity: Option<&'a ChainIdentityGuard>,
    /// Set by an upstream error: the node may have been replaced, so a batch
    /// rechecks the identity before its next forward.
    upstream_error_seen: AtomicBool,
}

/// The outcome of `force_include`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IncludeError {
    /// The upstream (or its identity) could not be reached.
    UpstreamUnavailable(String),
    /// Anything else (not found, not pending, other chain, node refused).
    Refused(String),
}

impl IncludeError {
    pub fn message(&self) -> &str {
        match self {
            IncludeError::UpstreamUnavailable(m) | IncludeError::Refused(m) => m,
        }
    }
}

fn db_error(id: Value, error: StorageError) -> RpcReply {
    RpcReply::Status(
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        error_value(id, -32603, format!("Internal error: {error}")),
    )
}

impl<'a> MempoolManager<'a> {
    pub fn new(
        storage: &'a Storage,
        upstream: &'a Upstream,
        target_url: &'a str,
        chain_identity: Option<&'a ChainIdentityGuard>,
    ) -> MempoolManager<'a> {
        MempoolManager {
            storage,
            upstream,
            target_url,
            chain_identity,
            upstream_error_seen: AtomicBool::new(false),
        }
    }

    /// The upstream's identity, the db reconciled with it. `fresh` asks the
    /// node even if a recent answer is cached. `None` without a guard.
    pub async fn check_chain_identity(
        &self,
        fresh: bool,
    ) -> Result<Option<ChainIdentity>, Unavailable> {
        if fresh {
            self.upstream_error_seen.store(false, Ordering::SeqCst);
        }
        match self.chain_identity {
            None => Ok(None),
            Some(guard) => Ok(Some(
                guard
                    .ensure(self.storage, self.target_url, fresh)
                    .await?
                    .identity,
            )),
        }
    }

    pub async fn settings(&self) -> Result<MempoolSettings, StorageError> {
        Ok(MempoolSettings {
            min_gas_price: self.storage.get_min_gas_price().await?,
            auto_forward: self.storage.is_auto_forward().await?,
            replacement_enabled: self.storage.is_replacement_enabled().await?,
            min_replacement_bump: self.storage.get_min_replacement_bump().await?,
        })
    }

    /// `eth_sendRawTransaction`: decode, validate, check the chain, filter,
    /// hold, then forward if auto-forward is on.
    pub async fn process_transaction(&self, raw_tx: &str, id: Value) -> RpcReply {
        let decoded = match decode_raw_transaction(raw_tx) {
            Ok(d) => d,
            Err(message) => {
                return RpcReply::Json(error_value(
                    id,
                    -32000,
                    format!("Failed to decode transaction: {message}"),
                ));
            }
        };
        if let Err(message) = validate_transaction(&decoded) {
            return RpcReply::Json(error_value(id, -32000, message));
        }

        // A transaction signed for another chain can never be valid here.
        let identity = match self.check_chain_identity(false).await {
            Ok(identity) => identity,
            Err(error) => {
                return RpcReply::Json(error_value(
                    id,
                    -32603,
                    format!("Upstream unavailable: {error}"),
                ));
            }
        };
        if let (Some(identity), Some(chain_id)) = (&identity, decoded.chain_id)
            && chain_id != identity.chain_id
        {
            return RpcReply::Json(error_value(
                id,
                -32000,
                format!(
                    "Transaction is for chain {chain_id}, upstream is chain {}",
                    identity.chain_id
                ),
            ));
        }

        let settings = match self.settings().await {
            Ok(s) => s,
            Err(e) => return db_error(id, e),
        };
        let context = FilterContext {
            storage: self.storage,
            min_gas_price: settings.min_gas_price,
            replacement_enabled: settings.replacement_enabled,
            min_replacement_bump: settings.min_replacement_bump,
        };
        match apply_filters(&decoded, &context).await {
            Ok(FilterResult::Accept) => {}
            Ok(FilterResult::Reject(reason)) => {
                return RpcReply::Json(error_value(id, -32000, reason));
            }
            Err(e) => return db_error(id, e),
        }

        let hash = decoded.hash.clone();
        if let Err(e) = self
            .storage
            .add_transaction(NewTransaction {
                hash: decoded.hash,
                raw_tx: raw_tx.to_string(),
                from: decoded.from,
                to: decoded.to,
                nonce: decoded.nonce,
                gas_price: decoded.gas_price,
                max_fee_per_gas: decoded.max_fee_per_gas,
                max_priority_fee_per_gas: decoded.max_priority_fee_per_gas,
                gas_limit: decoded.gas_limit,
                value: decoded.value,
                data: decoded.data,
                chain_id: decoded.chain_id,
                tx_type: decoded.tx_type.as_str(),
            })
            .await
        {
            return db_error(id, e);
        }

        if settings.auto_forward {
            return self.forward_transaction(&hash, raw_tx, id).await;
        }
        // Held: accepted into the local mempool, not forwarded yet.
        RpcReply::Json(result_value(id, Value::String(hash)))
    }

    /// Send a held transaction to the node; on success it is `forwarded`.
    /// The node's answer is returned as is (a JSON-RPC error from the node
    /// leaves it pending).
    pub async fn forward_transaction(&self, hash: &str, raw_tx: &str, id: Value) -> RpcReply {
        // The TypeScript server forwarded with `id: requestId ?? 1`.
        let id = if id.is_null() { json!(1) } else { id };
        let request = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "eth_sendRawTransaction",
            "params": [raw_tx],
        });
        let forwarded = self.upstream.forward(self.target_url, &request).await;
        if matches!(forwarded, Ok(Forwarded::HttpError(_)) | Err(_)) {
            self.upstream_error_seen.store(true, Ordering::SeqCst);
        }
        match forwarded {
            Ok(forwarded) => {
                let failed = forwarded.value().get("error").is_some_and(|e| !e.is_null());
                if !failed
                    && let Err(e) = self
                        .storage
                        .update_status(hash, Status::Forwarded, None)
                        .await
                {
                    return db_error(id, e);
                }
                match forwarded {
                    Forwarded::Json(bytes) => RpcReply::Raw(bytes),
                    Forwarded::HttpError(value) => RpcReply::Json(value),
                }
            }
            Err(unavailable) => RpcReply::Status(
                axum::http::StatusCode::BAD_GATEWAY,
                error_value(id, -32603, format!("Upstream unavailable: {unavailable}")),
            ),
        }
    }
}

impl MempoolManager<'_> {
    /// Forward a held transaction now (hidden ones too). `identity`: an
    /// identity already checked fresh by the caller (one check for a
    /// batch); otherwise, or after an upstream error, the upstream is asked
    /// now, since a held transaction must never reach another chain.
    pub async fn force_include(
        &self,
        hash: &str,
        identity: Option<&ChainIdentity>,
    ) -> Result<(), IncludeError> {
        let mut identity = identity.cloned();
        if identity.is_none() || self.upstream_error_seen.load(Ordering::SeqCst) {
            identity = self.check_chain_identity(true).await.map_err(|e| {
                IncludeError::UpstreamUnavailable(format!("Upstream unavailable: {e}"))
            })?;
        }

        // Read after the check: a changed chain identity has wiped the db.
        let tx = self
            .storage
            .get_transaction(hash, true)
            .await
            .map_err(|e| IncludeError::Refused(format!("Internal error: {e}")))?
            .ok_or_else(|| IncludeError::Refused(format!("Transaction {hash} not found")))?;
        if !tx.is_pending() {
            return Err(IncludeError::Refused(format!(
                "Transaction already {}",
                tx.status
            )));
        }
        if let (Some(identity), Some(chain_id)) = (&identity, tx.chain_id)
            && chain_id as u64 != identity.chain_id
        {
            return Err(IncludeError::Refused(format!(
                "Transaction is for chain {chain_id}, upstream is chain {}",
                identity.chain_id
            )));
        }

        match self
            .forward_transaction(hash, &tx.raw_tx, Value::Null)
            .await
        {
            RpcReply::Status(_, value) => Err(IncludeError::UpstreamUnavailable(
                value["error"]["message"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            )),
            reply => {
                let value = match reply {
                    RpcReply::Json(v) => v,
                    RpcReply::Raw(bytes) => serde_json::from_slice(&bytes).unwrap_or(Value::Null),
                    RpcReply::Status(..) => unreachable!(),
                };
                match value.get("error").filter(|e| !e.is_null()) {
                    Some(error) => Err(IncludeError::Refused(js_message(error))),
                    None => Ok(()),
                }
            }
        }
    }

    /// Forward every pending (visible) transaction, sender by sender in
    /// nonce order, after one fresh identity check. When the upstream cannot
    /// be asked, nothing is forwarded and every held transaction counts as
    /// failed.
    pub async fn flush_pending(&self) -> Result<(u64, u64), StorageError> {
        let identity = match self.check_chain_identity(true).await {
            Ok(identity) => identity,
            Err(error) => {
                let held = self
                    .storage
                    .get_pending_transactions(TransactionFilter::default())
                    .await?;
                tracing::warn!("flush skipped: {error}");
                return Ok((0, held.len() as u64));
            }
        };
        let pending = self
            .storage
            .get_pending_transactions(TransactionFilter::default())
            .await?;

        // senders in order of first appearance (oldest first), each by nonce
        let mut by_sender: Vec<(String, Vec<PendingTransaction>)> = vec![];
        for tx in pending {
            match by_sender.iter_mut().find(|(from, _)| *from == tx.from) {
                Some((_, list)) => list.push(tx),
                None => by_sender.push((tx.from.clone(), vec![tx])),
            }
        }
        let (mut forwarded, mut failed) = (0, 0);
        for (_, mut txs) in by_sender {
            txs.sort_by_key(|t| t.nonce);
            for tx in txs {
                match self.force_include(&tx.hash, identity.as_ref()).await {
                    Ok(()) => forwarded += 1,
                    Err(_) => failed += 1,
                }
            }
        }
        Ok((forwarded, failed))
    }

    /// Mark a pending transaction dropped (it stays in the history).
    pub async fn drop_transaction(
        &self,
        hash: &str,
        reason: Option<String>,
    ) -> Result<bool, StorageError> {
        match self.storage.get_transaction(hash, true).await? {
            Some(tx) if tx.is_pending() => {
                self.storage
                    .update_status(
                        hash,
                        Status::Dropped,
                        Some(reason.unwrap_or_else(|| "Manually dropped".into())),
                    )
                    .await?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Hide a transaction (soft delete, can be restored).
    pub async fn hide_transaction(&self, hash: &str) -> Result<Result<(), String>, StorageError> {
        let Some(tx) = self.storage.get_transaction(hash, true).await? else {
            return Ok(Err(format!("Transaction {hash} not found")));
        };
        if tx.deleted_at.is_some_and(|d| d != 0) {
            return Ok(Err("Transaction already hidden".into()));
        }
        self.storage.hide_transaction(hash).await?;
        Ok(Ok(()))
    }

    /// Show a hidden transaction again.
    pub async fn restore_transaction(
        &self,
        hash: &str,
    ) -> Result<Result<(), String>, StorageError> {
        let Some(tx) = self.storage.get_transaction(hash, true).await? else {
            return Ok(Err(format!("Transaction {hash} not found")));
        };
        if !tx.deleted_at.is_some_and(|d| d != 0) {
            return Ok(Err("Transaction is not hidden".into()));
        }
        self.storage.restore_transaction(hash).await?;
        Ok(Ok(()))
    }
}

/// `error.message` of a JSON-RPC error, as JavaScript would read it.
fn js_message(error: &Value) -> String {
    match error.get("message") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => "undefined".into(),
        Some(v) => v.to_string(),
    }
}

#[cfg(test)]
mod tests;
