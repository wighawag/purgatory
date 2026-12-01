//! Port of `packages/server/test/mempool/state.test.ts` (against a fake
//! node instead of anvil; the manager has no chain identity guard, as in
//! the TypeScript tests).

use super::*;
use crate::test_support::*;

async fn setup() -> (Storage, Upstream, FakeNode) {
    (
        memory_storage().await,
        Upstream::new(),
        FakeNode::start().await,
    )
}

fn manager<'a>(
    storage: &'a Storage,
    upstream: &'a Upstream,
    node: &'a FakeNode,
) -> MempoolManager<'a> {
    MempoolManager {
        storage,
        upstream,
        target_url: &node.url,
        chain_identity: None,
    }
}

fn legacy(nonce: u64, gas_price: f64) -> String {
    signed_transaction(TxParams {
        value: ether(0.001),
        nonce,
        gas_price: Some(gwei(gas_price)),
        ..Default::default()
    })
}

fn reply_json(reply: RpcReply) -> Value {
    match reply {
        RpcReply::Json(v) | RpcReply::Status(_, v) => v,
        RpcReply::Raw(bytes) => serde_json::from_slice(&bytes).unwrap(),
    }
}

fn is_hash(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.len() == 66
            && s.starts_with("0x")
            && s[2..]
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    })
}

pub(crate) async fn status(storage: &Storage, hash: &str) -> String {
    storage
        .get_transaction(hash, false)
        .await
        .unwrap()
        .unwrap()
        .status
}

// === getState ===

#[tokio::test]
async fn returns_current_mempool_state() {
    let (s, u, n) = setup().await;
    s.set_min_gas_price(U256::from(gwei(5.0))).await.unwrap();
    s.set_auto_forward(false).await.unwrap();
    let state = manager(&s, &u, &n).settings().await.unwrap();
    assert_eq!(state.min_gas_price, U256::from(gwei(5.0)));
    assert!(!state.auto_forward);
}

#[tokio::test]
async fn returns_default_state_when_not_set() {
    let (s, u, n) = setup().await;
    let state = manager(&s, &u, &n).settings().await.unwrap();
    assert_eq!(state.min_gas_price, U256::ZERO);
    assert!(state.auto_forward);
}

// === processTransaction ===

#[tokio::test]
async fn processes_valid_transaction_and_stores_in_mempool_auto_forward_off() {
    let (s, u, n) = setup().await;
    s.set_auto_forward(false).await.unwrap();
    let response = reply_json(
        manager(&s, &u, &n)
            .process_transaction(&legacy(0, 10.0), json!(1))
            .await,
    );
    assert!(response.get("error").is_none(), "{response}");
    assert!(is_hash(&response["result"]), "{response}");
    assert_eq!(
        status(&s, response["result"].as_str().unwrap()).await,
        "pending"
    );
    assert_eq!(n.raw_transactions_received(), 0);
}

#[tokio::test]
async fn processes_and_forwards_transaction_when_auto_forward_is_on() {
    let (s, u, n) = setup().await;
    s.set_auto_forward(true).await.unwrap();
    let response = reply_json(
        manager(&s, &u, &n)
            .process_transaction(&legacy(100, 10.0), json!(1))
            .await,
    );
    assert!(is_hash(&response["result"]), "{response}");
    assert_eq!(
        status(&s, response["result"].as_str().unwrap()).await,
        "forwarded"
    );
    assert_eq!(n.raw_transactions_received(), 1);
}

#[tokio::test]
async fn returns_error_for_invalid_transaction_data() {
    let (s, u, n) = setup().await;
    let response = reply_json(
        manager(&s, &u, &n)
            .process_transaction("0xinvalid", json!(1))
            .await,
    );
    assert_eq!(response["error"]["code"], -32000);
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Failed to decode")
    );
}

#[tokio::test]
async fn rejects_transaction_below_minimum_gas_price() {
    let (s, u, n) = setup().await;
    s.set_auto_forward(false).await.unwrap();
    s.set_min_gas_price(U256::from(gwei(100.0))).await.unwrap();
    let response = reply_json(
        manager(&s, &u, &n)
            .process_transaction(&legacy(0, 1.0), json!(1))
            .await,
    );
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap()
            .contains("below minimum")
    );
}

// === beyond the TypeScript suite ===

#[tokio::test]
async fn forwards_with_id_1_when_the_request_id_is_null() {
    let (s, u, n) = setup().await;
    let response = reply_json(
        manager(&s, &u, &n)
            .process_transaction(&legacy(7, 10.0), Value::Null)
            .await,
    );
    assert_eq!(response["id"], 1);
    assert_eq!(n.received.lock().unwrap().last().unwrap()["id"], 1);
}

#[tokio::test]
async fn refuses_a_transaction_for_another_chain_than_the_guard_reports() {
    let (s, u, n) = setup().await;
    let guard =
        crate::chain::ChainIdentityGuard::new(crate::chain::GuardOptions::new(u.clone(), 2000));
    let m = MempoolManager {
        chain_identity: Some(&guard),
        ..manager(&s, &u, &n)
    };
    let raw = signed_transaction(TxParams {
        chain_id: 1,
        gas_price: Some(gwei(1.0)),
        ..Default::default()
    });
    let response = reply_json(m.process_transaction(&raw, json!(1)).await);
    assert_eq!(
        response["error"]["message"],
        "Transaction is for chain 1, upstream is chain 31337"
    );
    assert_eq!(n.raw_transactions_received(), 0);
}
