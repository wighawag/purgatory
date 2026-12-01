//! JSON-RPC endpoint (`POST /` and `POST /rpc`).

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::server::AppState;
use crate::upstream::Forwarded;

pub fn error_value(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message.into()},
    })
}

pub fn result_value(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn json_response(status: StatusCode, value: &Value) -> Response {
    (status, axum::Json(value)).into_response()
}

fn raw_json_response(bytes: Bytes) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], bytes).into_response()
}

/// A parsed, validated JSON-RPC request.
pub struct RpcRequest {
    /// The whole request object, forwarded as is.
    pub raw: Value,
    pub id: Value,
    /// `None` when `method` is not a string (it is still forwarded).
    pub method: Option<String>,
}

impl RpcRequest {
    pub fn param(&self, index: usize) -> Option<&Value> {
        self.raw.get("params").and_then(|p| p.get(index))
    }
}

/// Parse and validate, with the TypeScript server's errors: `-32700` for
/// invalid JSON, `-32600` when `jsonrpc` is not "2.0" or `method` is missing
/// (a batch array is refused this way too, with id `null`).
#[allow(clippy::result_large_err)]
fn parse(body: &[u8]) -> Result<RpcRequest, Response> {
    let raw: Value = serde_json::from_slice(body).map_err(|_| {
        json_response(
            StatusCode::BAD_REQUEST,
            &error_value(Value::Null, -32700, "Parse error"),
        )
    })?;
    let id = raw.get("id").cloned().unwrap_or(Value::Null);
    let valid_version = raw.get("jsonrpc") == Some(&Value::String("2.0".into()));
    let method = raw.get("method");
    let has_method = match method {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(_) => true,
    };
    if !valid_version || !has_method {
        return Err(json_response(
            StatusCode::BAD_REQUEST,
            &error_value(id, -32600, "Invalid Request"),
        ));
    }
    let method = method.and_then(Value::as_str).map(str::to_string);
    Ok(RpcRequest { raw, id, method })
}

pub async fn handle(State(state): State<AppState>, body: Bytes) -> Response {
    let target_url = state.config.rpc_url.clone();
    if target_url.is_empty() {
        return json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error_value(Value::Null, -32603, "RPC_URL not configured"),
        );
    }

    let request = match parse(&body) {
        Ok(r) => r,
        Err(response) => return response,
    };

    // Bind the db to the upstream's chain before reading or writing it
    // (cached; a changed identity wipes the db, see `chain`). When the node
    // cannot be asked, only accepting a transaction is refused: other
    // requests go on as before (they reach the node or fail there).
    if let Err(error) = state
        .chain_identity
        .ensure(&state.storage, &target_url, false)
        .await
        && request.method.as_deref() == Some("eth_sendRawTransaction")
    {
        return json_response(
            StatusCode::BAD_GATEWAY,
            &error_value(
                request.id.clone(),
                -32603,
                format!("Upstream unavailable: {error}"),
            ),
        );
    }

    // Seam: the intercepted methods plug in here (later tasks); everything
    // else is forwarded.
    forward(&state, &target_url, &request).await
}

/// Forward the request to the upstream and return its answer as is.
pub async fn forward(state: &AppState, target_url: &str, request: &RpcRequest) -> Response {
    match state.upstream.forward(target_url, &request.raw).await {
        Ok(Forwarded::Json(bytes)) => raw_json_response(bytes),
        Ok(Forwarded::HttpError(value)) => json_response(StatusCode::OK, &value),
        Err(unavailable) => json_response(
            StatusCode::BAD_GATEWAY,
            &error_value(
                request.id.clone(),
                -32603,
                format!("Upstream unavailable: {unavailable}"),
            ),
        ),
    }
}
