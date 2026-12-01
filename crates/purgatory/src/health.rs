//! `GET /health` and `GET /health/upstream`.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::server::AppState;
use crate::time::{iso_timestamp, now_millis};

pub async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "timestamp": iso_timestamp(now_millis()),
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

fn unavailable(message: String) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"status": "error", "message": message})),
    )
        .into_response()
}

pub async fn upstream(State(state): State<AppState>) -> Response {
    let target_url = &state.config.rpc_url;
    if target_url.is_empty() {
        return unavailable("RPC_URL not configured".into());
    }
    let body = br#"{"jsonrpc":"2.0","id":1,"method":"eth_chainId","params":[]}"#.to_vec();
    let response = match state.upstream.post(target_url, body).await {
        Ok(r) => r,
        Err(message) => return unavailable(message),
    };
    if !response.status.is_success() {
        return unavailable(format!("Upstream returned {}", response.status.as_u16()));
    }
    let data: Value = match serde_json::from_slice(&response.body) {
        Ok(v) => v,
        Err(e) => return unavailable(e.to_string()),
    };
    let mut answer = json!({"status": "ok"});
    // `chainId` is omitted when the node gave no result, as JSON.stringify
    // drops `undefined`.
    if let Some(chain_id) = data.get("result") {
        answer["chainId"] = chain_id.clone();
    }
    answer["targetUrl"] = Value::String(target_url.clone());
    Json(answer).into_response()
}
