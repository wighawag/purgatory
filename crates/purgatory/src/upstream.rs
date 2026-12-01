//! HTTP client for the upstream node.

use std::sync::{Arc, OnceLock};

use axum::body::Bytes;
use serde_json::{Value, json};

/// Called with the upstream URL whenever the upstream cannot be reached or
/// answers with an HTTP error (the node may have been replaced; the chain
/// identity guard uses it to recheck).
pub type ErrorHook = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub struct Upstream {
    client: reqwest::Client,
    on_error: Arc<OnceLock<ErrorHook>>,
}

/// The answer to a forwarded JSON-RPC request.
#[derive(Debug)]
pub enum Forwarded {
    /// The upstream's JSON body, returned to the caller as is.
    Json(Bytes),
    /// The upstream answered with an HTTP error: a JSON-RPC error
    /// (`-32603 Upstream error: <status> <text>`) for the caller.
    HttpError(Value),
}

impl Forwarded {
    /// The response parsed as JSON.
    pub fn value(&self) -> Value {
        match self {
            Forwarded::Json(bytes) => serde_json::from_slice(bytes).unwrap_or(Value::Null),
            Forwarded::HttpError(v) => v.clone(),
        }
    }
}

/// The upstream could not be reached, or answered something that is not
/// JSON.
#[derive(Debug, Clone)]
pub struct Unavailable(pub String);

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unavailable {}

/// A raw HTTP answer.
pub struct RawResponse {
    pub status: reqwest::StatusCode,
    pub body: Bytes,
}

impl RawResponse {
    pub fn status_text(&self) -> String {
        format!(
            "{} {}",
            self.status.as_u16(),
            self.status.canonical_reason().unwrap_or("")
        )
    }
}

impl Default for Upstream {
    fn default() -> Self {
        Self::new()
    }
}

impl Upstream {
    pub fn new() -> Upstream {
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("http client");
        Upstream {
            client,
            on_error: Arc::new(OnceLock::new()),
        }
    }

    /// Install the error hook (once).
    pub fn set_error_hook(&self, hook: ErrorHook) {
        let _ = self.on_error.set(hook);
    }

    fn upstream_error(&self, url: &str) {
        if let Some(hook) = self.on_error.get() {
            hook(url);
        }
    }

    /// POST a JSON body; no hook, no interpretation.
    pub async fn post(&self, url: &str, body: Vec<u8>) -> Result<RawResponse, String> {
        let response = self
            .client
            .post(url)
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(error_message)?;
        let status = response.status();
        let body = response.bytes().await.map_err(error_message)?;
        Ok(RawResponse { status, body })
    }

    /// Forward a JSON-RPC request to the upstream. A transport error or an
    /// HTTP error status triggers the error hook.
    pub async fn forward(&self, url: &str, request: &Value) -> Result<Forwarded, Unavailable> {
        let body = serde_json::to_vec(request).expect("json");
        let response = match self.post(url, body).await {
            Ok(r) => r,
            Err(message) => {
                self.upstream_error(url);
                return Err(Unavailable(message));
            }
        };
        if !response.status.is_success() {
            self.upstream_error(url);
            let id = request.get("id").cloned().unwrap_or(Value::Null);
            tracing::error!("Upstream error: {}", response.status_text());
            return Ok(Forwarded::HttpError(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32603,
                    "message": format!("Upstream error: {}", response.status_text()),
                },
            })));
        }
        if serde_json::from_slice::<serde::de::IgnoredAny>(&response.body).is_err() {
            return Err(Unavailable(format!(
                "upstream {url} answered with invalid JSON"
            )));
        }
        Ok(Forwarded::Json(response.body))
    }
}

/// The error and its causes, e.g. `error sending request: connection refused`.
fn error_message(error: reqwest::Error) -> String {
    let mut message = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        let text = cause.to_string();
        if !message.contains(&text) {
            message.push_str(": ");
            message.push_str(&text);
        }
        source = cause.source();
    }
    message
}
