//! Port of `packages/server/test/storage/mempool.test.ts`.

use super::*;
use crate::test_support::memory_storage;

pub(crate) const FROM: &str = "0x70997970c51812dc3a010c7d01b50e0d17dc79c8";
pub(crate) const TO: &str = "0x3c44cdddb6a900fa2b585dd299e03d12fa4293bc";

pub(crate) fn gwei(n: u64) -> U256 {
    U256::from(n) * U256::from(1_000_000_000u64)
}

/// The `baseTx` of the TypeScript suite: legacy, 10 gwei, 1 ether.
pub(crate) fn base_tx(hash: &str, nonce: u64) -> NewTransaction {
    NewTransaction {
        hash: hash.to_string(),
        raw_tx: "0xf86c...".into(),
        from: FROM.into(),
        to: Some(TO.into()),
        nonce,
        gas_price: Some(gwei(10)),
        max_fee_per_gas: None,
        max_priority_fee_per_gas: None,
        gas_limit: U256::from(21000),
        value: U256::from(1_000_000_000_000_000_000u128),
        data: None,
        chain_id: Some(31337),
        tx_type: "legacy",
    }
}

pub(crate) fn h(c: char) -> String {
    format!("0x{}", c.to_string().repeat(64))
}

// === addTransaction ===

#[tokio::test]
async fn adds_and_retrieves_a_transaction() {
    let s = memory_storage().await;
    let tx = base_tx(
        "0x1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef",
        0,
    );
    s.add_transaction(tx.clone()).await.unwrap();
    let r = s.get_transaction(&tx.hash, false).await.unwrap().unwrap();
    assert_eq!(r.hash, tx.hash);
    assert_eq!(r.from, FROM);
    assert_eq!(r.to.as_deref(), Some(TO));
    assert_eq!(r.nonce, 0);
    assert_eq!(r.gas_price, Some(gwei(10)));
    assert_eq!(r.value, tx.value);
    assert_eq!(r.status, "pending");
}

#[tokio::test]
async fn stores_eip1559_transaction_fields() {
    let s = memory_storage().await;
    let tx = NewTransaction {
        gas_price: None,
        max_fee_per_gas: Some(gwei(20)),
        max_priority_fee_per_gas: Some(gwei(2)),
        tx_type: "eip1559",
        ..base_tx(
            "0xabcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890",
            1,
        )
    };
    s.add_transaction(tx.clone()).await.unwrap();
    let r = s.get_transaction(&tx.hash, false).await.unwrap().unwrap();
    assert_eq!(r.max_fee_per_gas, Some(gwei(20)));
    assert_eq!(r.max_priority_fee_per_gas, Some(gwei(2)));
    assert_eq!(r.gas_price, None);
    assert_eq!(r.tx_type, "eip1559");
}

#[tokio::test]
async fn stores_contract_creation_transaction_null_to() {
    let s = memory_storage().await;
    let tx = NewTransaction {
        to: None,
        data: Some("0x6080604052...".into()),
        ..base_tx(
            "0xfedcba0987654321fedcba0987654321fedcba0987654321fedcba0987654321",
            2,
        )
    };
    s.add_transaction(tx.clone()).await.unwrap();
    let r = s.get_transaction(&tx.hash, false).await.unwrap().unwrap();
    assert_eq!(r.to, None);
    assert_eq!(r.data.as_deref(), Some("0x6080604052..."));
}

#[tokio::test]
async fn revives_a_discarded_hidden_transaction_on_resubmit_instead_of_throwing() {
    let s = memory_storage().await;
    let tx = base_tx(&h('1'), 5);
    s.add_transaction(tx.clone()).await.unwrap();
    // discarded in the UI (soft delete)
    s.hide_transaction(&tx.hash).await.unwrap();
    assert!(s.get_transaction(&tx.hash, false).await.unwrap().is_none());
    // the same raw tx resubmitted: no error, back to visible + pending
    s.add_transaction(tx.clone()).await.unwrap();
    let r = s.get_transaction(&tx.hash, false).await.unwrap().unwrap();
    assert_eq!(r.status, "pending");
    assert_eq!(r.deleted_at, None);
}

#[tokio::test]
async fn revives_a_dropped_transaction_on_resubmit_and_clears_drop_metadata() {
    let s = memory_storage().await;
    let tx = base_tx(&h('2'), 6);
    s.add_transaction(tx.clone()).await.unwrap();
    s.update_status(&tx.hash, Status::Dropped, Some("Manually dropped".into()))
        .await
        .unwrap();
    s.add_transaction(tx.clone()).await.unwrap();
    let r = s.get_transaction(&tx.hash, false).await.unwrap().unwrap();
    assert_eq!(r.status, "pending");
    assert_eq!(r.dropped_at, None);
    assert_eq!(r.drop_reason, None);
}

// === getTransaction ===

#[tokio::test]
async fn returns_none_for_non_existent_transaction() {
    let s = memory_storage().await;
    assert!(s.get_transaction(&h('0'), false).await.unwrap().is_none());
}

// === getTransactionsBySender ===

#[tokio::test]
async fn returns_transactions_for_a_specific_sender_sorted_by_nonce() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('2'), 2)).await.unwrap();
    s.add_transaction(base_tx(&h('0'), 0)).await.unwrap();
    s.add_transaction(base_tx(&h('1'), 1)).await.unwrap();
    let txs = s.get_transactions_by_sender(FROM).await.unwrap();
    assert_eq!(
        txs.iter().map(|t| t.nonce).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
}

#[tokio::test]
async fn returns_empty_for_sender_with_no_transactions() {
    let s = memory_storage().await;
    let txs = s
        .get_transactions_by_sender("0x0000000000000000000000000000000000000000")
        .await
        .unwrap();
    assert!(txs.is_empty());
}

// === updateStatus ===

#[tokio::test]
async fn updates_status_to_forwarded_with_timestamp() {
    let s = memory_storage().await;
    let tx = base_tx(&h('a'), 0);
    s.add_transaction(tx.clone()).await.unwrap();
    s.update_status(&tx.hash, Status::Forwarded, None)
        .await
        .unwrap();
    let r = s.get_transaction(&tx.hash, false).await.unwrap().unwrap();
    assert_eq!(r.status, "forwarded");
    assert!(r.forwarded_at.unwrap() > 0);
}

#[tokio::test]
async fn updates_status_to_dropped_with_reason() {
    let s = memory_storage().await;
    let tx = base_tx(&h('a'), 0);
    s.add_transaction(tx.clone()).await.unwrap();
    s.update_status(&tx.hash, Status::Dropped, Some("Gas price too low".into()))
        .await
        .unwrap();
    let r = s.get_transaction(&tx.hash, false).await.unwrap().unwrap();
    assert_eq!(r.status, "dropped");
    assert!(r.dropped_at.is_some());
    assert_eq!(r.drop_reason.as_deref(), Some("Gas price too low"));
}

#[tokio::test]
async fn updates_status_to_replaced_with_reason() {
    let s = memory_storage().await;
    let tx = base_tx(&h('a'), 0);
    s.add_transaction(tx.clone()).await.unwrap();
    s.update_status(
        &tx.hash,
        Status::Replaced,
        Some("Replaced by 0xabcd...".into()),
    )
    .await
    .unwrap();
    let r = s.get_transaction(&tx.hash, false).await.unwrap().unwrap();
    assert_eq!(r.status, "replaced");
    assert_eq!(r.drop_reason.as_deref(), Some("Replaced by 0xabcd..."));
}

// === state management ===

#[tokio::test]
async fn gets_and_sets_state_values() {
    let s = memory_storage().await;
    s.set_state(keys::MIN_GAS_PRICE, "1000000000".into())
        .await
        .unwrap();
    assert_eq!(
        s.get_state(keys::MIN_GAS_PRICE).await.unwrap().as_deref(),
        Some("1000000000")
    );
}

#[tokio::test]
async fn returns_none_for_non_existent_state() {
    let s = memory_storage().await;
    assert_eq!(s.get_state("non_existent_key").await.unwrap(), None);
}

#[tokio::test]
async fn gets_and_sets_min_gas_price() {
    let s = memory_storage().await;
    s.set_min_gas_price(gwei(50)).await.unwrap();
    assert_eq!(s.get_min_gas_price().await.unwrap(), gwei(50));
}

#[tokio::test]
async fn returns_0_for_unset_min_gas_price() {
    let s = memory_storage().await;
    assert_eq!(s.get_min_gas_price().await.unwrap(), U256::ZERO);
}

#[tokio::test]
async fn gets_and_sets_auto_forward_flag() {
    let s = memory_storage().await;
    assert!(s.is_auto_forward().await.unwrap());
    s.set_auto_forward(false).await.unwrap();
    assert!(!s.is_auto_forward().await.unwrap());
    s.set_auto_forward(true).await.unwrap();
    assert!(s.is_auto_forward().await.unwrap());
}

#[tokio::test]
async fn gets_and_sets_replacement_enabled_flag() {
    let s = memory_storage().await;
    assert!(!s.is_replacement_enabled().await.unwrap());
    s.set_replacement_enabled(true).await.unwrap();
    assert!(s.is_replacement_enabled().await.unwrap());
    s.set_replacement_enabled(false).await.unwrap();
    assert!(!s.is_replacement_enabled().await.unwrap());
}

#[tokio::test]
async fn gets_and_sets_min_replacement_bump() {
    let s = memory_storage().await;
    assert_eq!(s.get_min_replacement_bump().await.unwrap(), 10);
    s.set_min_replacement_bump("20".into()).await.unwrap();
    assert_eq!(s.get_min_replacement_bump().await.unwrap(), 20);
    s.set_min_replacement_bump("5".into()).await.unwrap();
    assert_eq!(s.get_min_replacement_bump().await.unwrap(), 5);
    // a fractional percentage is read as parseInt does
    s.set_min_replacement_bump("12.5".into()).await.unwrap();
    assert_eq!(s.get_min_replacement_bump().await.unwrap(), 12);
}
