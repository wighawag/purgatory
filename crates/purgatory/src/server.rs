//! The HTTP router and the state every handler shares.

use std::ops::Deref;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};

use crate::chain::{ChainIdentityGuard, GuardOptions};
use crate::config::Config;
use crate::storage::Storage;
use crate::upstream::Upstream;
use crate::{admin, api, cors, health, rpc, ui};

pub struct App {
    pub config: Config,
    pub storage: Storage,
    pub upstream: Upstream,
    /// One guard per server, shared by every route, so the upstream's
    /// identity is cached once and a changed chain wipes the db once.
    pub chain_identity: ChainIdentityGuard,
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
        Self::with_guard_options(config, storage, |o| o)
    }

    /// `customize` adjusts the chain identity guard's options (tests inject
    /// a clock and an identity fetcher).
    pub fn with_guard_options(
        config: Config,
        storage: Storage,
        customize: impl FnOnce(GuardOptions) -> GuardOptions,
    ) -> AppState {
        let upstream = Upstream::new();
        let options = customize(GuardOptions::new(
            upstream.clone(),
            config.chain_recheck_interval_ms,
        ));
        let chain_identity = ChainIdentityGuard::new(options);
        // Any upstream transport or HTTP error: the node may have been
        // replaced, ask for its identity again.
        let guard = chain_identity.clone();
        upstream.set_error_hook(Arc::new(move |url| guard.invalidate(Some(url))));
        AppState(Arc::new(App {
            config,
            storage,
            upstream,
            chain_identity,
        }))
    }
}

async fn not_found() -> (StatusCode, &'static str) {
    (StatusCode::NOT_FOUND, "404 Not Found")
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", post(rpc::handle).get(ui::redirect_root))
        .route("/rpc", post(rpc::handle))
        .route("/health", get(health::health))
        .route("/health/upstream", get(health::upstream))
        .route("/ui", get(ui::root))
        .route("/ui/", get(ui::root))
        .route("/ui/{*path}", get(ui::file))
        .nest("/api/mempool", api::routes())
        .route("/api/admin/reset-db", post(admin::reset_db))
        .route(
            "/api/admin/check-chain-identity",
            post(admin::check_chain_identity),
        )
        .route("/api/admin/setup-db", post(admin::setup_db))
        .route("/api/admin/tx/hide", post(admin::hide_tx))
        .route("/api/admin/tx/restore", post(admin::restore_tx))
        .route("/api/admin/tx/hidden", get(admin::hidden_txs))
        .fallback(not_found)
        .method_not_allowed_fallback(not_found)
        .layer(axum::middleware::from_fn(cors::cors))
        .with_state(state)
}

#[cfg(test)]
mod tests;
