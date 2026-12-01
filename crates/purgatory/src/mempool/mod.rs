//! The local mempool: what happens to an `eth_sendRawTransaction`, and the
//! operations on held transactions.

pub mod decoder;
pub mod filters;

use alloy_primitives::U256;
use serde_json::{Value, json};

use crate::chain::{ChainIdentity, ChainIdentityGuard};
use crate::rpc::{RpcReply, error_value, result_value};
use crate::storage::{NewTransaction, Status, Storage, StorageError};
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
}

fn db_error(id: Value, error: StorageError) -> RpcReply {
    RpcReply::Status(
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        error_value(id, -32603, format!("Internal error: {error}")),
    )
}

impl<'a> MempoolManager<'a> {
    /// The upstream's identity, the db reconciled with it. `fresh` asks the
    /// node even if a recent answer is cached. `None` without a guard.
    pub async fn check_chain_identity(
        &self,
        fresh: bool,
    ) -> Result<Option<ChainIdentity>, Unavailable> {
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
        match self.upstream.forward(self.target_url, &request).await {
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

#[cfg(test)]
mod tests;
