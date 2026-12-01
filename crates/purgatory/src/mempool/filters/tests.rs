//! Port of `packages/server/test/mempool/filters.test.ts`.

use super::*;
use crate::mempool::decoder::decode_raw_transaction;
use crate::storage::{NewTransaction, Storage};
use crate::test_support::*;

fn legacy(nonce: u64, value: f64, gas_price: f64) -> String {
    signed_transaction(TxParams {
        value: ether(value),
        nonce,
        gas_price: Some(gwei(gas_price)),
        ..Default::default()
    })
}

fn decoded(raw: &str) -> DecodedTransaction {
    decode_raw_transaction(raw).unwrap()
}

/// Store a decoded transaction, as the TypeScript tests did with
/// `storage.addTransaction({...decoded})`.
async fn store(storage: &Storage, raw: &str) -> DecodedTransaction {
    let d = decoded(raw);
    storage
        .add_transaction(NewTransaction {
            hash: d.hash.clone(),
            raw_tx: raw.to_string(),
            from: d.from.clone(),
            to: d.to.clone(),
            nonce: d.nonce,
            gas_price: d.gas_price,
            max_fee_per_gas: d.max_fee_per_gas,
            max_priority_fee_per_gas: d.max_priority_fee_per_gas,
            gas_limit: d.gas_limit,
            value: d.value,
            data: d.data.clone(),
            chain_id: d.chain_id,
            tx_type: d.tx_type.as_str(),
        })
        .await
        .unwrap();
    d
}

fn context(
    storage: &Storage,
    min_gas_price: u128,
    replacement: bool,
    bump: i64,
) -> FilterContext<'_> {
    FilterContext {
        storage,
        min_gas_price: U256::from(min_gas_price),
        replacement_enabled: replacement,
        min_replacement_bump: bump,
    }
}

async fn status(storage: &Storage, hash: &str) -> String {
    storage
        .get_transaction(hash, false)
        .await
        .unwrap()
        .unwrap()
        .status
}

// === applyFilters ===

#[tokio::test]
async fn accepts_transaction_above_minimum_gas_price() {
    let s = memory_storage().await;
    let tx = decoded(&legacy(0, 1.0, 10.0));
    let result = apply_filters(&tx, &context(&s, gwei(5.0), false, 10))
        .await
        .unwrap();
    assert_eq!(result, FilterResult::Accept);
}

#[tokio::test]
async fn rejects_transaction_below_minimum_gas_price() {
    let s = memory_storage().await;
    let tx = decoded(&legacy(0, 1.0, 1.0));
    let result = apply_filters(&tx, &context(&s, gwei(10.0), false, 10))
        .await
        .unwrap();
    match result {
        FilterResult::Reject(reason) => assert!(reason.contains("below minimum"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn accepts_eip1559_transaction_with_sufficient_max_fee_per_gas() {
    let s = memory_storage().await;
    let tx = decoded(&signed_transaction(TxParams {
        value: ether(1.0),
        max_fee_per_gas: Some(gwei(20.0)),
        max_priority_fee_per_gas: Some(gwei(2.0)),
        ..Default::default()
    }));
    let result = apply_filters(&tx, &context(&s, gwei(10.0), false, 10))
        .await
        .unwrap();
    assert_eq!(result, FilterResult::Accept);
}

#[tokio::test]
async fn accepts_replacement_transaction_with_10_percent_higher_gas_when_replacement_enabled() {
    let s = memory_storage().await;
    let existing = store(&s, &legacy(0, 1.0, 10.0)).await;
    // 20% higher (> 10% required)
    let replacement = decoded(&legacy(0, 1.0, 12.0));
    let result = apply_filters(&replacement, &context(&s, 0, true, 10))
        .await
        .unwrap();
    assert_eq!(result, FilterResult::Accept);
    // the old transaction is marked as replaced
    assert_eq!(status(&s, &existing.hash).await, "replaced");
}

#[tokio::test]
async fn rejects_replacement_transaction_with_insufficient_gas_bump_when_replacement_enabled() {
    let s = memory_storage().await;
    store(&s, &legacy(0, 1.0, 10.0)).await;
    // only 5% higher (< 10% required)
    let replacement = decoded(&legacy(0, 1.5, 10.5));
    let result = apply_filters(&replacement, &context(&s, 0, true, 10))
        .await
        .unwrap();
    match result {
        FilterResult::Reject(reason) => {
            assert!(
                reason.contains("Replacement requires 10% gas bump"),
                "{reason}"
            )
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn accepts_transaction_when_no_min_gas_price_is_set() {
    let s = memory_storage().await;
    let tx = decoded(&legacy(0, 1.0, 1.0));
    let result = apply_filters(&tx, &context(&s, 0, false, 10))
        .await
        .unwrap();
    assert_eq!(result, FilterResult::Accept);
}

#[tokio::test]
async fn accepts_multiple_transactions_with_same_nonce_when_replacement_disabled() {
    let s = memory_storage().await;
    let existing = store(&s, &legacy(0, 1.0, 10.0)).await;
    // same nonce, lower gas: would be rejected in node-like mode
    let tx = decoded(&legacy(0, 2.0, 5.0));
    let result = apply_filters(&tx, &context(&s, 0, false, 10))
        .await
        .unwrap();
    assert_eq!(result, FilterResult::Accept);
    // the old transaction is NOT marked as replaced
    assert_eq!(status(&s, &existing.hash).await, "pending");
}

#[tokio::test]
async fn uses_configurable_bump_percentage() {
    let s = memory_storage().await;
    store(&s, &legacy(0, 1.0, 10.0)).await;
    // 15% higher
    let replacement = decoded(&legacy(0, 1.0, 11.5));
    // with 20% required, 15% is rejected
    match apply_filters(&replacement, &context(&s, 0, true, 20))
        .await
        .unwrap()
    {
        FilterResult::Reject(reason) => {
            assert!(
                reason.contains("Replacement requires 20% gas bump"),
                "{reason}"
            )
        }
        other => panic!("{other:?}"),
    }
    // with 10% required, 15% is accepted
    let result = apply_filters(&replacement, &context(&s, 0, true, 10))
        .await
        .unwrap();
    assert_eq!(result, FilterResult::Accept);
}

// === checkNonceGap ===

#[tokio::test]
async fn detects_nonce_gap_when_there_are_missing_nonces() {
    let s = memory_storage().await;
    let tx = decoded(&legacy(5, 1.0, 10.0));
    // on-chain nonce 3: 3 is the first missing nonce
    assert_eq!(check_nonce_gap(&tx, &s, 3).await.unwrap(), Some(3));
}

#[tokio::test]
async fn no_gap_when_nonces_are_sequential_in_pending() {
    let s = memory_storage().await;
    for nonce in [3, 4] {
        store(&s, &legacy(nonce, 0.1, 10.0)).await;
    }
    let tx = decoded(&legacy(5, 1.0, 10.0));
    assert_eq!(check_nonce_gap(&tx, &s, 3).await.unwrap(), None);
}

#[tokio::test]
async fn no_gap_when_transaction_is_the_next_expected_nonce() {
    let s = memory_storage().await;
    let tx = decoded(&legacy(5, 1.0, 10.0));
    assert_eq!(check_nonce_gap(&tx, &s, 5).await.unwrap(), None);
}
