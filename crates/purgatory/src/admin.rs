//! `/api/admin/*`.

use std::collections::HashMap;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::api::{db_error, json_body, server_error, transaction_infos};
use crate::server::AppState;

/// `POST /api/admin/check-chain-identity`: check now (fresh) that the db
/// belongs to the upstream's chain, wiping it if not. The same check runs on
/// its own before RPC requests and before forwarding held transactions.
pub async fn check_chain_identity(State(state): State<AppState>) -> Response {
    let target_url = &state.config.rpc_url;
    if target_url.is_empty() {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"success": false, "error": "RPC_URL not configured"})),
        )
            .into_response();
    }
    match state
        .chain_identity
        .ensure(&state.storage, target_url, true)
        .await
    {
        Ok(check) => Json(json!({
            "success": true,
            "identity": check.identity.to_json(),
            "reset": check.reset,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"success": false, "error": error.0})),
        )
            .into_response(),
    }
}

/// `POST /api/admin/reset-db`: wipe the db (held transactions, history,
/// settings). Allowed unless `DEV` is "", "0" or "false".
pub async fn reset_db(State(state): State<AppState>) -> Response {
    if !state.config.dev_allowed() {
        return server_error("Error", "can only reset db in dev mode ");
    }
    if let Err(e) = state.storage.reset().await {
        return db_error(e);
    }
    // The stored chain identity went with the reset: ask the node again.
    state.chain_identity.invalidate(None);
    Json(json!({"success": true})).into_response()
}

/// `POST /api/admin/setup-db`: create what is missing (idempotent).
pub async fn setup_db(State(state): State<AppState>) -> Response {
    match state.storage.setup().await {
        Ok(()) => Json(json!({"success": true})).into_response(),
        Err(e) => db_error(e),
    }
}

fn body_hash(body: &Bytes) -> Result<String, Response> {
    let body = json_body(body)?;
    match body.get("hash") {
        Some(Value::String(s)) if !s.is_empty() => Ok(s.clone()),
        Some(v) if !v.is_null() && v != &json!(false) && v != &json!(0) => Ok(v.to_string()),
        _ => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "hash is required"})),
        )
            .into_response()),
    }
}

/// `POST /api/admin/tx/hide` `{hash}` (no existence check).
pub async fn hide_tx(State(state): State<AppState>, body: Bytes) -> Response {
    let hash = match body_hash(&body) {
        Ok(h) => h,
        Err(r) => return r,
    };
    match state.storage.hide_transaction(&hash).await {
        Ok(()) => Json(json!({"success": true, "hash": hash})).into_response(),
        Err(e) => db_error(e),
    }
}

/// `POST /api/admin/tx/restore` `{hash}` (no existence check).
pub async fn restore_tx(State(state): State<AppState>, body: Bytes) -> Response {
    let hash = match body_hash(&body) {
        Ok(h) => h,
        Err(r) => return r,
    };
    match state.storage.restore_transaction(&hash).await {
        Ok(()) => Json(json!({"success": true, "hash": hash})).into_response(),
        Err(e) => db_error(e),
    }
}

/// `GET /api/admin/tx/hidden?address=`: `{transactions}` as
/// `TransactionInfo` (TypeScript serialized its domain objects here, which
/// failed on their bigint fields as soon as one transaction was hidden).
pub async fn hidden_txs(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    match state
        .storage
        .get_hidden_transactions(query.get("address").cloned())
        .await
    {
        Ok(txs) => Json(json!({"transactions": transaction_infos(&txs)})).into_response(),
        Err(e) => db_error(e),
    }
}
