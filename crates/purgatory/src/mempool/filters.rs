//! Acceptance rules for an incoming transaction.

use alloy_primitives::U256;

use super::decoder::DecodedTransaction;
use crate::storage::{Result, Status, Storage};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterResult {
    Accept,
    Reject(String),
}

pub struct FilterContext<'a> {
    pub storage: &'a Storage,
    pub min_gas_price: U256,
    pub replacement_enabled: bool,
    pub min_replacement_bump: i64,
}

/// Minimum gas price on the effective price; then, in replacement mode, a
/// held transaction with the same sender and nonce must be outbid by the
/// configured bump (it is marked `replaced`). With replacement off, several
/// transactions may share a nonce (debug mode).
pub async fn apply_filters(
    tx: &DecodedTransaction,
    context: &FilterContext<'_>,
) -> Result<FilterResult> {
    let effective = tx.effective_gas_price();
    if effective < context.min_gas_price {
        return Ok(FilterResult::Reject(format!(
            "Gas price {effective} below minimum {}",
            context.min_gas_price
        )));
    }

    if context.replacement_enabled {
        let existing = context.storage.get_transactions_by_sender(&tx.from).await?;
        if let Some(conflicting) = existing.iter().find(|e| e.nonce == tx.nonce as i64) {
            let existing_price = conflicting.replacement_price();
            let bump = context.min_replacement_bump;
            let multiplier = U256::from((100 + bump).max(0) as u64);
            let min_replacement = existing_price.saturating_mul(multiplier) / U256::from(100);
            if effective < min_replacement {
                return Ok(FilterResult::Reject(format!(
                    "Replacement requires {bump}% gas bump. Need {min_replacement}, got {effective}"
                )));
            }
            context
                .storage
                .update_status(
                    &conflicting.hash,
                    Status::Replaced,
                    Some(format!("Replaced by {}", tx.hash)),
                )
                .await?;
        }
    }

    Ok(FilterResult::Accept)
}

/// Whether nonces are missing between the on-chain nonce and `tx`'s,
/// counting the sender's held transactions (`expected` = first missing).
pub async fn check_nonce_gap(
    tx: &DecodedTransaction,
    storage: &Storage,
    on_chain_nonce: u64,
) -> Result<Option<u64>> {
    let held = storage.get_transactions_by_sender(&tx.from).await?;
    let mut nonces: std::collections::HashSet<i64> = held.iter().map(|t| t.nonce).collect();
    nonces.insert(tx.nonce as i64);
    Ok((on_chain_nonce..tx.nonce).find(|n| !nonces.contains(&(*n as i64))))
}

#[cfg(test)]
mod tests;
