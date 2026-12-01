//! `/api/admin/*`.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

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
