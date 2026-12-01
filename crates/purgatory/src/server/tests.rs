//! Server-level tests with an injected chain identity fetcher (port of the
//! "chain identity in the server" cases of `guard.test.ts`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::Body;
use axum::http::Request;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::chain::ChainIdentity;
use crate::config::{Config, DbLocation};
use crate::upstream::Unavailable;

pub(crate) fn config(rpc_url: &str) -> Config {
    Config::try_resolve(["purgatory", "--rpc-url", rpc_url], &Default::default()).unwrap()
}

pub(crate) async fn memory_storage() -> Storage {
    let s = Storage::open(&DbLocation::Memory).unwrap();
    s.setup().await.unwrap();
    s
}

pub(crate) async fn call(app: &Router, path: &str, body: Value) -> (u16, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A fake node answering `eth_chainId` with 31337, on a local port.
pub(crate) async fn fake_node() -> String {
    let app = Router::new().route(
        "/",
        post(|axum::Json(req): axum::Json<Value>| async move {
            axum::Json(json!({"jsonrpc": "2.0", "id": req["id"], "result": "0x7a69"}))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

#[tokio::test]
async fn rechecks_the_identity_after_an_upstream_error_on_a_proxied_request() {
    let fetches = Arc::new(AtomicUsize::new(0));
    let counter = fetches.clone();
    // nothing listens there: the proxied request fails
    let state = AppState::with_guard_options(
        config("http://127.0.0.1:9"),
        memory_storage().await,
        move |mut o| {
            o.recheck_interval_ms = 60_000;
            o.log = Arc::new(|_| {});
            o.fetch_identity = Arc::new(move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Ok(ChainIdentity::new(31337, "0xaaaa")) })
            });
            o
        },
    );
    let app = router(state);
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "eth_blockNumber", "params": []});
    call(&app, "/rpc", request.clone()).await;
    call(&app, "/rpc", request).await;
    assert_eq!(fetches.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn refuses_a_transaction_but_lets_reads_through_when_the_node_identity_cannot_be_read() {
    // a live node, but its identity cannot be read
    let storage = memory_storage().await;
    let state =
        AppState::with_guard_options(config(&fake_node().await), storage.clone(), |mut o| {
            o.log = Arc::new(|_| {});
            o.fetch_identity =
                Arc::new(|_| Box::pin(async { Err(Unavailable("429 Too Many Requests".into())) }));
            o
        });
    let app = router(state);

    let (status, read) = call(
        &app,
        "/rpc",
        json!({"jsonrpc": "2.0", "id": 7, "method": "eth_chainId", "params": []}),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(read["result"], "0x7a69");

    // the gate refuses before the transaction is even decoded
    let (status, sent) = call(
        &app,
        "/rpc",
        json!({"jsonrpc": "2.0", "id": 7, "method": "eth_sendRawTransaction", "params": ["0x00"]}),
    )
    .await;
    assert_eq!(status, 502);
    assert_eq!(sent["id"], 7);
    assert!(
        sent["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Upstream unavailable: 429")
    );
    let held: i64 = storage
        .with(|c| c.query_row("SELECT COUNT(*) FROM PendingTransactions", [], |r| r.get(0)))
        .await
        .unwrap();
    assert_eq!(held, 0);
}

#[tokio::test]
async fn reset_db_is_refused_when_dev_is_false_and_allowed_when_unset() {
    let env = [("DEV".to_string(), "false".to_string())].into();
    let refused =
        Config::try_resolve(["purgatory", "--rpc-url", "http://127.0.0.1:9"], &env).unwrap();
    let storage = memory_storage().await;
    storage.set_auto_forward(false).await.unwrap();
    let app = router(AppState::new(refused, storage.clone()));
    let (status, body) = call(&app, "/api/admin/reset-db", json!({})).await;
    assert_eq!(status, 500);
    assert_eq!(body["success"], false);
    assert!(!storage.is_auto_forward().await.unwrap());

    let app = router(AppState::new(config("http://127.0.0.1:9"), storage.clone()));
    let (status, body) = call(&app, "/api/admin/reset-db", json!({})).await;
    assert_eq!((status, body), (200, json!({"success": true})));
    assert!(storage.is_auto_forward().await.unwrap());
}
