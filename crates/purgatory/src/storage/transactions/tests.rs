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

// === getPendingTransactions ===

fn from_other(mut tx: NewTransaction) -> NewTransaction {
    tx.from = "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266".into();
    tx
}

#[tokio::test]
async fn returns_only_pending_transactions() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('1'), 0)).await.unwrap();
    s.add_transaction(base_tx(&h('2'), 1)).await.unwrap();
    s.update_status(&h('1'), Status::Forwarded, None)
        .await
        .unwrap();
    let pending = s
        .get_pending_transactions(Default::default())
        .await
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].hash, h('2'));
}

#[tokio::test]
async fn filters_by_from_address() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('1'), 0)).await.unwrap();
    s.add_transaction(from_other(base_tx(&h('2'), 0)))
        .await
        .unwrap();
    let txs = s
        .get_pending_transactions(TransactionFilter {
            from: Some(FROM.into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(txs.len(), 1);
    assert_eq!(txs[0].from, FROM);
}

fn numbered(i: u64) -> String {
    format!("0x{:0>64}", i + 1)
}

#[tokio::test]
async fn supports_pagination_with_limit_and_offset() {
    let s = memory_storage().await;
    for i in 0..5 {
        s.add_transaction(base_tx(&numbered(i), i)).await.unwrap();
    }
    let page = |offset| TransactionFilter {
        limit: Some(2),
        offset: Some(offset),
        ..Default::default()
    };
    let page1 = s.get_pending_transactions(page(0)).await.unwrap();
    let page2 = s.get_pending_transactions(page(2)).await.unwrap();
    assert_eq!(page1.len(), 2);
    assert_eq!(page2.len(), 2);
    assert_ne!(page1[0].hash, page2[0].hash);
}

// === removeTransaction ===

#[tokio::test]
async fn removes_a_transaction() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('a'), 0)).await.unwrap();
    s.remove_transaction(&h('a')).await.unwrap();
    assert!(s.get_transaction(&h('a'), false).await.unwrap().is_none());
}

// === clearPending ===

#[tokio::test]
async fn clears_all_pending_transactions() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('1'), 0)).await.unwrap();
    s.add_transaction(base_tx(&h('2'), 1)).await.unwrap();
    // a forwarded one is not cleared
    s.update_status(&h('1'), Status::Forwarded, None)
        .await
        .unwrap();
    s.clear_pending().await.unwrap();
    assert!(
        s.get_pending_transactions(Default::default())
            .await
            .unwrap()
            .is_empty()
    );
    let forwarded = s.get_transaction(&h('1'), false).await.unwrap().unwrap();
    assert_eq!(forwarded.status, "forwarded");
}

// === getStats ===

#[tokio::test]
async fn returns_correct_statistics() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('1'), 0)).await.unwrap();
    s.add_transaction(base_tx(&h('2'), 1)).await.unwrap();
    s.add_transaction(from_other(base_tx(&h('3'), 2)))
        .await
        .unwrap();
    s.update_status(&h('1'), Status::Forwarded, None)
        .await
        .unwrap();
    s.update_status(&h('2'), Status::Dropped, None)
        .await
        .unwrap();
    let stats = s.get_stats().await.unwrap();
    assert_eq!(stats.total_pending, 1);
    assert_eq!(stats.total_forwarded, 1);
    assert_eq!(stats.total_dropped, 1);
    // only one sender has a pending transaction
    assert_eq!(stats.unique_senders, 1);
}

// === getNonceConflicts ===

#[tokio::test]
async fn returns_no_conflicts_when_nonces_differ() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('1'), 0)).await.unwrap();
    s.add_transaction(base_tx(&h('2'), 1)).await.unwrap();
    assert!(s.get_nonce_conflicts().await.unwrap().is_empty());
}

#[tokio::test]
async fn detects_nonce_conflicts_for_same_sender() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('1'), 0)).await.unwrap();
    s.add_transaction(base_tx(&h('2'), 0)).await.unwrap();
    let conflicts = s.get_nonce_conflicts().await.unwrap();
    assert_eq!(conflicts.len(), 1);
    let hashes = &conflicts[&format!("{FROM}:0")];
    assert_eq!(hashes.len(), 2);
    assert!(hashes.contains(&h('1')));
    assert!(hashes.contains(&h('2')));
}

#[tokio::test]
async fn only_includes_pending_transactions_in_conflicts() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('1'), 0)).await.unwrap();
    s.add_transaction(base_tx(&h('2'), 0)).await.unwrap();
    s.update_status(&h('1'), Status::Forwarded, None)
        .await
        .unwrap();
    assert!(s.get_nonce_conflicts().await.unwrap().is_empty());
}

// === hideTransaction ===

#[tokio::test]
async fn hides_a_transaction_and_excludes_it_from_normal_queries() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('a'), 0)).await.unwrap();
    assert!(s.get_transaction(&h('a'), false).await.unwrap().is_some());
    s.hide_transaction(&h('a')).await.unwrap();
    assert!(s.get_transaction(&h('a'), false).await.unwrap().is_none());
    assert!(s.get_transactions_by_sender(FROM).await.unwrap().is_empty());
    let with_hidden = s.get_transaction(&h('a'), true).await.unwrap().unwrap();
    assert!(with_hidden.deleted_at.is_some());
}

#[tokio::test]
async fn hides_multiple_transactions_from_same_sender() {
    let s = memory_storage().await;
    for i in 0..3 {
        s.add_transaction(base_tx(&numbered(i), i)).await.unwrap();
    }
    // hide nonce 1
    s.hide_transaction(&numbered(1)).await.unwrap();
    let visible = s.get_transactions_by_sender(FROM).await.unwrap();
    assert_eq!(
        visible.iter().map(|t| t.nonce).collect::<Vec<_>>(),
        vec![0, 2]
    );
}

// === restoreTransaction ===

#[tokio::test]
async fn restores_a_hidden_transaction() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('a'), 0)).await.unwrap();
    s.hide_transaction(&h('a')).await.unwrap();
    assert!(s.get_transaction(&h('a'), false).await.unwrap().is_none());
    s.restore_transaction(&h('a')).await.unwrap();
    let visible = s.get_transaction(&h('a'), false).await.unwrap().unwrap();
    assert_eq!(visible.deleted_at, None);
    assert_eq!(s.get_transactions_by_sender(FROM).await.unwrap().len(), 1);
}

// === getHiddenTransactions ===

#[tokio::test]
async fn returns_all_hidden_transactions() {
    let s = memory_storage().await;
    for i in 0..3 {
        s.add_transaction(base_tx(&numbered(i), i)).await.unwrap();
    }
    s.hide_transaction(&numbered(1)).await.unwrap();
    s.hide_transaction(&numbered(2)).await.unwrap();
    let hidden = s.get_hidden_transactions(None).await.unwrap();
    assert_eq!(
        hidden.iter().map(|t| t.nonce).collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[tokio::test]
async fn filters_hidden_transactions_by_sender() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('1'), 0)).await.unwrap();
    s.add_transaction(from_other(base_tx(&h('2'), 0)))
        .await
        .unwrap();
    s.hide_transaction(&h('1')).await.unwrap();
    s.hide_transaction(&h('2')).await.unwrap();
    let hidden = s.get_hidden_transactions(Some(FROM.into())).await.unwrap();
    assert_eq!(hidden.len(), 1);
    assert_eq!(hidden[0].from, FROM);
}

#[tokio::test]
async fn compares_gas_prices_as_integers() {
    let s = memory_storage().await;
    s.add_transaction(base_tx(&h('1'), 0)).await.unwrap(); // 10 gwei
    let mut cheap = base_tx(&h('2'), 1);
    cheap.gas_price = Some(gwei(2));
    s.add_transaction(cheap).await.unwrap();
    let at_least_5 = s
        .get_pending_transactions(TransactionFilter {
            min_gas_price: Some(gwei(5)),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(at_least_5.len(), 1);
    assert_eq!(at_least_5[0].hash, h('1'));
    let at_most_5 = s
        .get_pending_transactions(TransactionFilter {
            max_gas_price: Some(gwei(5)),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(at_most_5[0].hash, h('2'));
}
