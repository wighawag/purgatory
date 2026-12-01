//! JSON-RPC endpoint (`POST /` and `POST /rpc`).

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::mempool::MempoolManager;
use crate::server::AppState;
use crate::upstream::Forwarded;

/// What a JSON-RPC handler answers.
pub enum RpcReply {
    /// A JSON body, HTTP 200.
    Json(Value),
    /// The upstream's JSON body as is, HTTP 200.
    Raw(Bytes),
    /// A JSON body with another status.
    Status(StatusCode, Value),
}

impl IntoResponse for RpcReply {
    fn into_response(self) -> Response {
        match self {
            RpcReply::Json(value) => json_response(StatusCode::OK, &value),
            RpcReply::Raw(bytes) => raw_json_response(bytes),
            RpcReply::Status(status, value) => json_response(status, &value),
        }
    }
}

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

    let mempool = MempoolManager {
        storage: &state.storage,
        upstream: &state.upstream,
        target_url: &target_url,
        chain_identity: Some(&state.chain_identity),
    };

    match request.method.as_deref() {
        Some("eth_sendRawTransaction") => {
            let raw_tx = match request.param(0) {
                Some(Value::String(s)) if !s.is_empty() => s.clone(),
                Some(v) if is_truthy(v) => v.to_string(),
                _ => {
                    return json_response(
                        StatusCode::BAD_REQUEST,
                        &error_value(request.id.clone(), -32602, "Missing transaction data"),
                    );
                }
            };
            return mempool
                .process_transaction(&raw_tx, request.id.clone())
                .await
                .into_response();
        }
        Some("eth_getTransactionByHash") => {
            let hash = match request.param(0) {
                Some(v) if is_truthy(v) => v.as_str().map(str::to_string),
                _ => {
                    return json_response(
                        StatusCode::BAD_REQUEST,
                        &error_value(request.id.clone(), -32602, "Missing transaction hash"),
                    );
                }
            };
            if let Some(hash) = hash {
                match state.storage.get_transaction(&hash, false).await {
                    Ok(Some(tx)) if tx.is_pending() => {
                        return json_response(
                            StatusCode::OK,
                            &result_value(request.id.clone(), local_pending_transaction(&tx)),
                        );
                    }
                    Ok(_) => {}
                    Err(e) => return internal_error(request.id.clone(), e),
                }
            }
        }
        Some("eth_getTransactionCount") => {
            if request.param(1).and_then(Value::as_str) == Some("pending")
                && let Some(reply) = pending_transaction_count(&state, &target_url, &request).await
            {
                return reply;
            }
        }
        _ => {}
    }

    forward(&state, &target_url, &request).await
}

/// JavaScript truthiness of a JSON value.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn internal_error(id: Value, error: impl std::fmt::Display) -> Response {
    json_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        &error_value(id, -32603, format!("Internal error: {error}")),
    )
}

fn hex_u256(v: alloy_primitives::U256) -> String {
    format!("{v:#x}")
}

/// A held pending transaction in the node's `eth_getTransactionByHash`
/// format (no block yet).
pub fn local_pending_transaction(tx: &crate::storage::PendingTransaction) -> Value {
    use alloy_primitives::U256;
    let mut result = json!({
        "hash": tx.hash,
        "from": tx.from,
        "to": tx.to,
        "nonce": format!("{:#x}", tx.nonce),
        "gasPrice": hex_u256(tx.gas_price.or(tx.max_fee_per_gas).unwrap_or(U256::ZERO)),
        "gas": hex_u256(tx.gas_limit),
        "value": hex_u256(tx.value),
        "input": tx.data.clone().unwrap_or_else(|| "0x".into()),
        "blockHash": null,
        "blockNumber": null,
        "transactionIndex": null,
    });
    // EIP-1559 fields and the chain id only when present (and non-zero).
    if let Some(v) = tx.max_fee_per_gas.filter(|v| !v.is_zero()) {
        result["maxFeePerGas"] = Value::String(hex_u256(v));
    }
    if let Some(v) = tx.max_priority_fee_per_gas.filter(|v| !v.is_zero()) {
        result["maxPriorityFeePerGas"] = Value::String(hex_u256(v));
    }
    result["type"] = Value::String(
        match tx.tx_type.as_str() {
            "legacy" => "0x0",
            "eip2930" => "0x1",
            _ => "0x2",
        }
        .into(),
    );
    if let Some(chain_id) = tx.chain_id.filter(|c| *c != 0) {
        result["chainId"] = Value::String(format!("{chain_id:#x}"));
    }
    result
}

/// `eth_getTransactionCount` with `pending`: the node's count, then the
/// contiguous nonces held locally. `None` falls through to a plain forward
/// (as the TypeScript server did when the node answered an error).
async fn pending_transaction_count(
    state: &AppState,
    target_url: &str,
    request: &RpcRequest,
) -> Option<Response> {
    let forwarded = match state.upstream.forward(target_url, &request.raw).await {
        Ok(f) => f,
        Err(unavailable) => {
            return Some(json_response(
                StatusCode::BAD_GATEWAY,
                &error_value(
                    request.id.clone(),
                    -32603,
                    format!("Upstream unavailable: {unavailable}"),
                ),
            ));
        }
    };
    let value = forwarded.value();
    let has_error = value.get("error").is_some_and(|e| !e.is_null());
    let result = value.get("result").filter(|r| is_truthy(r))?;
    if has_error {
        return None;
    }
    let node_count = result
        .as_str()
        .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
        .unwrap_or(0);
    let address = request.param(0).and_then(Value::as_str).unwrap_or("");
    let local = match state.storage.get_transactions_by_sender(address).await {
        Ok(l) => l,
        Err(e) => return Some(internal_error(request.id.clone(), e)),
    };
    if local.is_empty() {
        // No local pending: the node's answer as is.
        return Some(match forwarded {
            Forwarded::Json(bytes) => raw_json_response(bytes),
            Forwarded::HttpError(v) => json_response(StatusCode::OK, &v),
        });
    }
    // Held nonces (sorted) extend the node's count while contiguous.
    let mut next = node_count as i64;
    for tx in &local {
        if tx.nonce == next {
            next += 1;
        } else if tx.nonce > next {
            break;
        }
    }
    Some(json_response(
        StatusCode::OK,
        &result_value(request.id.clone(), Value::String(format!("{next:#x}"))),
    ))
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
