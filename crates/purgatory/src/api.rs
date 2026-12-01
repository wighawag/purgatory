//! `/api/mempool/*`: the management API (same paths, status codes and JSON
//! shapes as the TypeScript server). Fields that were `undefined` in
//! TypeScript are omitted, `null` ones stay `null`; wei values are `0x` hex;
//! timestamps unix seconds.

use std::collections::HashMap;

use alloy_primitives::U256;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::{Map, Value, json};

use crate::mempool::{IncludeError, MempoolManager};
use crate::server::AppState;
use crate::storage::{PendingTransaction, StorageError, TransactionFilter, parse_int};
use crate::time::now_secs;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/state", get(state))
        .route("/gas-price", post(set_gas_price))
        .route("/auto-forward", post(set_auto_forward))
        .route("/replacement-mode", post(set_replacement_mode))
        .route("/replacement-bump", post(set_replacement_bump))
        .route("/stats", get(stats))
        .route("/pending", get(pending))
        .route("/history", get(history))
        .route("/tx/{hash}", get(transaction))
        .route("/sender/{address}", get(sender))
        .route("/include/{hash}", post(include))
        .route("/drop/{hash}", post(drop_one))
        .route("/include-batch", post(include_batch))
        .route("/drop-batch", post(drop_batch))
        .route("/flush", post(flush))
        .route("/clear", delete(clear))
        .route("/hide/{hash}", post(hide))
        .route("/restore/{hash}", post(restore))
        .route("/hidden", get(hidden))
}

// === responses ===

pub fn ok(data: Value) -> Response {
    Json(json!({"success": true, "data": data})).into_response()
}

pub fn fail(status: StatusCode, error: impl Into<String>) -> Response {
    (
        status,
        Json(json!({"success": false, "error": error.into()})),
    )
        .into_response()
}

/// The TypeScript server's catch-all error (Hono `onError`): 500 with an
/// `errors` list.
pub fn server_error(name: &str, message: impl Into<String>) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({
            "success": false,
            "errors": [{"name": name, "code": 5000, "message": message.into()}],
        })),
    )
        .into_response()
}

pub fn db_error(error: StorageError) -> Response {
    server_error("Error", format!("db error: {error}"))
}

/// A JSON request body, or the error TypeScript answered for invalid JSON.
pub fn json_body(body: &Bytes) -> Result<Value, Response> {
    serde_json::from_slice(body).map_err(|e| server_error("SyntaxError", e.to_string()))
}

fn hex(v: U256) -> String {
    format!("{v:#x}")
}

/// `TransactionInfo` of the TypeScript API.
pub fn transaction_info(tx: &PendingTransaction) -> Value {
    let mut info = Map::new();
    info.insert("hash".into(), json!(tx.hash));
    info.insert("from".into(), json!(tx.from));
    info.insert("to".into(), json!(tx.to));
    info.insert("nonce".into(), json!(tx.nonce));
    info.insert(
        "gasPrice".into(),
        json!(hex(tx
            .gas_price
            .or(tx.max_fee_per_gas)
            .unwrap_or(U256::ZERO))),
    );
    if let Some(v) = tx.max_fee_per_gas.filter(|v| !v.is_zero()) {
        info.insert("maxFeePerGas".into(), json!(hex(v)));
    }
    if let Some(v) = tx.max_priority_fee_per_gas.filter(|v| !v.is_zero()) {
        info.insert("maxPriorityFee".into(), json!(hex(v)));
    }
    info.insert("gasLimit".into(), json!(hex(tx.gas_limit)));
    info.insert("value".into(), json!(hex(tx.value)));
    info.insert("data".into(), json!(tx.data));
    info.insert("status".into(), json!(tx.status));
    info.insert("createdAt".into(), json!(tx.created_at));
    if let Some(v) = tx.forwarded_at {
        info.insert("forwardedAt".into(), json!(v));
    }
    if let Some(v) = tx.dropped_at {
        info.insert("droppedAt".into(), json!(v));
    }
    if let Some(v) = &tx.drop_reason {
        info.insert("dropReason".into(), json!(v));
    }
    Value::Object(info)
}

pub fn transaction_infos(txs: &[PendingTransaction]) -> Value {
    Value::Array(txs.iter().map(transaction_info).collect())
}

/// A JSON number as JavaScript prints it (`10`, not `10.0`).
fn js_number(n: &serde_json::Number) -> (String, Value) {
    match n.as_f64() {
        Some(f) if f.fract() == 0.0 && f.abs() < 9.007_199_254_740_992e15 => {
            let i = f as i64;
            (i.to_string(), json!(i))
        }
        _ => (n.to_string(), Value::Number(n.clone())),
    }
}

/// JavaScript `BigInt(value)` for the minimum gas price: decimal or
/// `0x`/`0o`/`0b` strings (whitespace trimmed, empty is 0), integral
/// numbers, booleans. Negative values are refused.
fn js_bigint(value: &Value) -> Option<U256> {
    match value {
        Value::Bool(b) => Some(U256::from(*b as u8)),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                return Some(U256::from(u));
            }
            let f = n.as_f64()?;
            (f.fract() == 0.0 && (0.0..1.8e19).contains(&f)).then(|| U256::from(f as u64))
        }
        Value::String(s) => {
            let s = s.trim();
            if s.is_empty() {
                return Some(U256::ZERO);
            }
            let (radix, digits) = match s.get(..2).map(str::to_ascii_lowercase).as_deref() {
                Some("0x") => (16, &s[2..]),
                Some("0o") => (8, &s[2..]),
                Some("0b") => (2, &s[2..]),
                _ => (10, s.strip_prefix('+').unwrap_or(s)),
            };
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                return None;
            }
            U256::from_str_radix(digits, radix as u64).ok()
        }
        _ => None,
    }
}

fn manager(state: &AppState) -> MempoolManager<'_> {
    MempoolManager::new(
        &state.storage,
        &state.upstream,
        &state.config.rpc_url,
        Some(&state.chain_identity),
    )
}

fn query_int(query: &HashMap<String, String>, key: &str) -> Option<i64> {
    query.get(key).and_then(|v| parse_int(v))
}

/// A JSON value used as a hash or address in a path-less body, as
/// JavaScript would turn it into a string.
fn js_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

// === state ===

async fn state(State(state): State<AppState>) -> Response {
    let settings = match manager(&state).settings().await {
        Ok(s) => s,
        Err(e) => return db_error(e),
    };
    ok(json!({
        "minGasPrice": hex(settings.min_gas_price),
        "autoForward": settings.auto_forward,
        "replacementEnabled": settings.replacement_enabled,
        "minReplacementBump": settings.min_replacement_bump,
    }))
}

async fn set_gas_price(State(state): State<AppState>, body: Bytes) -> Response {
    let body = match json_body(&body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let Some(price) = js_bigint(body.get("minGasPrice").unwrap_or(&Value::Null)) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid gas price format");
    };
    if let Err(e) = state.storage.set_min_gas_price(price).await {
        return db_error(e);
    }
    ok(json!({"minGasPrice": hex(price)}))
}

fn enabled_flag(body: &Value) -> Result<bool, Response> {
    body.get("enabled")
        .and_then(Value::as_bool)
        .ok_or_else(|| fail(StatusCode::BAD_REQUEST, "enabled must be a boolean"))
}

async fn set_auto_forward(State(state): State<AppState>, body: Bytes) -> Response {
    let enabled = match json_body(&body).and_then(|b| enabled_flag(&b)) {
        Ok(e) => e,
        Err(r) => return r,
    };
    if let Err(e) = state.storage.set_auto_forward(enabled).await {
        return db_error(e);
    }
    ok(json!({"autoForward": enabled}))
}

async fn set_replacement_mode(State(state): State<AppState>, body: Bytes) -> Response {
    let enabled = match json_body(&body).and_then(|b| enabled_flag(&b)) {
        Ok(e) => e,
        Err(r) => return r,
    };
    if let Err(e) = state.storage.set_replacement_enabled(enabled).await {
        return db_error(e);
    }
    ok(json!({"replacementEnabled": enabled}))
}

async fn set_replacement_bump(State(state): State<AppState>, body: Bytes) -> Response {
    let body = match json_body(&body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let percent = match body.get("percent") {
        Some(Value::Number(n)) if n.as_f64().is_some_and(|f| (0.0..=1000.0).contains(&f)) => n,
        _ => {
            return fail(
                StatusCode::BAD_REQUEST,
                "percent must be a number between 0 and 1000",
            );
        }
    };
    let (stored, echoed) = js_number(percent);
    if let Err(e) = state.storage.set_min_replacement_bump(stored).await {
        return db_error(e);
    }
    ok(json!({"minReplacementBump": echoed}))
}

// === queries ===

async fn stats(State(state): State<AppState>) -> Response {
    let stats = match state.storage.get_stats().await {
        Ok(s) => s,
        Err(e) => return db_error(e),
    };
    let mut info = Map::new();
    info.insert("totalPending".into(), json!(stats.total_pending));
    info.insert("totalForwarded".into(), json!(stats.total_forwarded));
    info.insert("totalDropped".into(), json!(stats.total_dropped));
    // seconds since the oldest pending transaction (omitted when none)
    if let Some(oldest) = stats.oldest_pending.filter(|o| *o != 0) {
        info.insert("oldestPendingAge".into(), json!(now_secs() - oldest));
    }
    info.insert("uniqueSenders".into(), json!(stats.unique_senders));
    ok(Value::Object(info))
}

async fn pending(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let filter = TransactionFilter {
        status: Some("pending".into()),
        from: query.get("from").map(|f| f.to_lowercase()),
        limit: query_int(&query, "limit"),
        offset: query_int(&query, "offset"),
        ..Default::default()
    };
    match state.storage.get_pending_transactions(filter).await {
        Ok(txs) => ok(transaction_infos(&txs)),
        Err(e) => db_error(e),
    }
}

async fn history(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let filter = TransactionFilter {
        status: query.get("status").cloned(),
        limit: parse_int(query.get("limit").map_or("50", String::as_str)),
        offset: parse_int(query.get("offset").map_or("0", String::as_str)),
        ..Default::default()
    };
    match state.storage.get_transaction_history(filter).await {
        Ok(txs) => ok(transaction_infos(&txs)),
        Err(e) => db_error(e),
    }
}

async fn transaction(State(state): State<AppState>, Path(hash): Path<String>) -> Response {
    match state.storage.get_transaction(&hash, false).await {
        Ok(Some(tx)) => ok(transaction_info(&tx)),
        Ok(None) => fail(StatusCode::NOT_FOUND, "Transaction not found"),
        Err(e) => db_error(e),
    }
}

async fn sender(State(state): State<AppState>, Path(address): Path<String>) -> Response {
    match state.storage.get_transactions_by_sender(&address).await {
        Ok(txs) => ok(transaction_infos(&txs)),
        Err(e) => db_error(e),
    }
}

async fn hidden(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    match state
        .storage
        .get_hidden_transactions(query.get("address").cloned())
        .await
    {
        Ok(txs) => ok(transaction_infos(&txs)),
        Err(e) => db_error(e),
    }
}

// === management ===

async fn include(State(state): State<AppState>, Path(hash): Path<String>) -> Response {
    match manager(&state).force_include(&hash, None).await {
        Ok(()) => ok(json!({"hash": hash, "status": "forwarded"})),
        Err(IncludeError::UpstreamUnavailable(m)) => fail(StatusCode::BAD_GATEWAY, m),
        Err(IncludeError::Refused(m)) => fail(StatusCode::BAD_REQUEST, m),
    }
}

async fn drop_one(
    State(state): State<AppState>,
    Path(hash): Path<String>,
    body: Bytes,
) -> Response {
    // no body (or not JSON): no reason
    let reason = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|b| b.get("reason").cloned())
        .filter(|r| !r.is_null())
        .map(|r| js_string(&r));
    let tx = match state.storage.get_transaction(&hash, false).await {
        Ok(Some(tx)) => tx,
        Ok(None) => return fail(StatusCode::NOT_FOUND, "Transaction not found"),
        Err(e) => return db_error(e),
    };
    if !tx.is_pending() {
        return fail(
            StatusCode::BAD_REQUEST,
            format!("Transaction is {}, not pending", tx.status),
        );
    }
    if let Err(e) = state
        .storage
        .update_status(
            &hash,
            crate::storage::Status::Dropped,
            Some(reason.unwrap_or_else(|| "Manually dropped".into())),
        )
        .await
    {
        return db_error(e);
    }
    ok(json!({"hash": hash, "status": "dropped"}))
}

fn hashes(body: &Value) -> Result<Vec<String>, Response> {
    match body.get("hashes") {
        Some(Value::Array(list)) => Ok(list.iter().map(js_string).collect()),
        _ => Err(server_error("TypeError", "body.hashes is not iterable")),
    }
}

async fn include_batch(State(state): State<AppState>, body: Bytes) -> Response {
    let body = match json_body(&body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let mempool = manager(&state);
    // one fresh chain identity check for the whole batch
    let identity = match mempool.check_chain_identity(true).await {
        Ok(identity) => identity,
        Err(e) => {
            return fail(
                StatusCode::BAD_GATEWAY,
                format!("Upstream unavailable: {e}"),
            );
        }
    };
    let hashes = match hashes(&body) {
        Ok(h) => h,
        Err(r) => return r,
    };
    let mut results = vec![];
    let (mut forwarded, mut failed) = (0, 0);
    for hash in hashes {
        let mut entry = Map::new();
        entry.insert("hash".into(), json!(hash));
        match mempool.force_include(&hash, identity.as_ref()).await {
            Ok(()) => {
                forwarded += 1;
                entry.insert("success".into(), json!(true));
            }
            Err(e) => {
                failed += 1;
                entry.insert("success".into(), json!(false));
                entry.insert("error".into(), json!(e.message()));
            }
        }
        results.push(Value::Object(entry));
    }
    ok(json!({"results": results, "forwarded": forwarded, "failed": failed}))
}

async fn drop_batch(State(state): State<AppState>, body: Bytes) -> Response {
    let body = match json_body(&body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let hashes = match hashes(&body) {
        Ok(h) => h,
        Err(r) => return r,
    };
    let reason = body
        .get("reason")
        .filter(|r| !r.is_null())
        .map(js_string)
        .unwrap_or_else(|| "Batch drop".into());
    let mut results = vec![];
    let mut dropped = 0;
    for hash in hashes {
        let pending = match state.storage.get_transaction(&hash, false).await {
            Ok(tx) => tx.is_some_and(|t| t.is_pending()),
            Err(e) => return db_error(e),
        };
        if pending {
            if let Err(e) = state
                .storage
                .update_status(&hash, crate::storage::Status::Dropped, Some(reason.clone()))
                .await
            {
                return db_error(e);
            }
            dropped += 1;
        }
        results.push(json!({"hash": hash, "dropped": pending}));
    }
    ok(json!({"results": results, "dropped": dropped}))
}

async fn flush(State(state): State<AppState>) -> Response {
    match manager(&state).flush_pending().await {
        Ok((forwarded, failed)) => ok(json!({"forwarded": forwarded, "failed": failed})),
        Err(e) => db_error(e),
    }
}

async fn clear(State(state): State<AppState>) -> Response {
    let cleared = match state.storage.get_stats().await {
        Ok(s) => s.total_pending,
        Err(e) => return db_error(e),
    };
    if let Err(e) = state.storage.clear_pending().await {
        return db_error(e);
    }
    ok(json!({"cleared": cleared}))
}

async fn hide(State(state): State<AppState>, Path(hash): Path<String>) -> Response {
    match manager(&state).hide_transaction(&hash).await {
        Ok(Ok(())) => ok(json!({"hash": hash, "hidden": true})),
        Ok(Err(m)) => fail(StatusCode::BAD_REQUEST, m),
        Err(e) => db_error(e),
    }
}

async fn restore(State(state): State<AppState>, Path(hash): Path<String>) -> Response {
    match manager(&state).restore_transaction(&hash).await {
        Ok(Ok(())) => ok(json!({"hash": hash, "restored": true})),
        Ok(Err(m)) => fail(StatusCode::BAD_REQUEST, m),
        Err(e) => db_error(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bigint_like_javascript() {
        assert_eq!(
            js_bigint(&json!("10000000000")),
            Some(U256::from(10_000_000_000u64))
        );
        assert_eq!(
            js_bigint(&json!("0x2540be400")),
            Some(U256::from(10_000_000_000u64))
        );
        assert_eq!(js_bigint(&json!(" 12 ")), Some(U256::from(12)));
        assert_eq!(js_bigint(&json!("")), Some(U256::ZERO));
        assert_eq!(js_bigint(&json!(5)), Some(U256::from(5)));
        assert_eq!(js_bigint(&json!("invalid")), None);
        assert_eq!(js_bigint(&json!("1.5")), None);
        assert_eq!(js_bigint(&json!(1.5)), None);
        assert_eq!(js_bigint(&json!(null)), None);
        assert_eq!(js_bigint(&json!("-5")), None);
    }

    #[test]
    fn numbers_like_javascript() {
        let n = |v: Value| match v {
            Value::Number(n) => js_number(&n),
            _ => unreachable!(),
        };
        assert_eq!(n(json!(10)).0, "10");
        assert_eq!(n(json!(10.0)), ("10".to_string(), json!(10)));
        assert_eq!(n(json!(12.5)).0, "12.5");
    }
}
