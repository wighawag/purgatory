//! The HTTP router and the state every handler shares.

use std::ops::Deref;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};

use crate::config::Config;
use crate::storage::Storage;
use crate::upstream::Upstream;
use crate::{cors, health, rpc};

pub struct App {
    pub config: Config,
    pub storage: Storage,
    pub upstream: Upstream,
}

#[derive(Clone)]
pub struct AppState(pub Arc<App>);

impl Deref for AppState {
    type Target = App;
    fn deref(&self) -> &App {
        &self.0
    }
}

impl AppState {
    pub fn new(config: Config, storage: Storage) -> AppState {
        AppState(Arc::new(App {
            config,
            storage,
            upstream: Upstream::new(),
        }))
    }
}

async fn not_found() -> (StatusCode, &'static str) {
    (StatusCode::NOT_FOUND, "404 Not Found")
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", post(rpc::handle))
        .route("/rpc", post(rpc::handle))
        .route("/health", get(health::health))
        .route("/health/upstream", get(health::upstream))
        .fallback(not_found)
        .method_not_allowed_fallback(not_found)
        .layer(axum::middleware::from_fn(cors::cors))
        .with_state(state)
}
