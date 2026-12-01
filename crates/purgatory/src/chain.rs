//! Chain identity: purgatory's db belongs to ONE chain, identified by its id
//! AND its genesis block hash. A dev node restarted on the same id (a new
//! anvil or hardhat run) is a different chain whose accounts, nonces and
//! contracts have nothing in common with the old one, so when the upstream
//! turns out to serve another chain the db is wiped exactly as `--reset-db`
//! does.
//!
//! A port of the TypeScript `ChainIdentityGuard`, including its subtle
//! parts: a per-URL cache valid for the recheck interval, a failure backoff,
//! a generation counter bumped by `invalidate` (a check started before it
//! neither fills the cache nor serves later callers), concurrent callers
//! sharing one in-flight check, and a compare-and-set before wiping.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::Shared;
use serde_json::{Value, json};

use crate::storage::{Storage, keys};
use crate::time::now_millis;
use crate::upstream::{Unavailable, Upstream};

pub const DEFAULT_RECHECK_INTERVAL_MS: u64 = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainIdentity {
    pub chain_id: u64,
    /// lowercase
    pub genesis_hash: String,
}

impl ChainIdentity {
    pub fn new(chain_id: u64, genesis_hash: &str) -> ChainIdentity {
        ChainIdentity {
            chain_id,
            genesis_hash: genesis_hash.to_lowercase(),
        }
    }

    /// `<chainId>:<genesisHash>`, as stored under `chain_identity`.
    pub fn format(&self) -> String {
        format!("{}:{}", self.chain_id, self.genesis_hash)
    }

    pub fn to_json(&self) -> Value {
        json!({"chainId": self.chain_id, "genesisHash": self.genesis_hash})
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainIdentityCheck {
    pub identity: ChainIdentity,
    /// true when the stored identity differed and the db was wiped
    pub reset: bool,
}

pub type CheckResult = Result<ChainIdentityCheck, Unavailable>;
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub type IdentityFetcher =
    Arc<dyn Fn(String) -> BoxFuture<Result<ChainIdentity, Unavailable>> + Send + Sync>;

/// What the guard needs from the db (a trait so tests can fake a stale read).
pub trait IdentityStore: Send + Sync + 'static {
    fn get_identity(&self) -> BoxFuture<Result<Option<String>, String>>;
    fn set_identity(&self, value: String) -> BoxFuture<Result<(), String>>;
    fn compare_and_set_identity(
        &self,
        expected: String,
        value: String,
    ) -> BoxFuture<Result<bool, String>>;
    fn reset(&self) -> BoxFuture<Result<(), String>>;
}

impl IdentityStore for Storage {
    fn get_identity(&self) -> BoxFuture<Result<Option<String>, String>> {
        let s = self.clone();
        Box::pin(async move {
            s.get_state(keys::CHAIN_IDENTITY)
                .await
                .map_err(|e| e.to_string())
        })
    }
    fn set_identity(&self, value: String) -> BoxFuture<Result<(), String>> {
        let s = self.clone();
        Box::pin(async move {
            s.set_state(keys::CHAIN_IDENTITY, value)
                .await
                .map_err(|e| e.to_string())
        })
    }
    fn compare_and_set_identity(
        &self,
        expected: String,
        value: String,
    ) -> BoxFuture<Result<bool, String>> {
        let s = self.clone();
        Box::pin(async move {
            s.compare_and_set_state(keys::CHAIN_IDENTITY, expected, value)
                .await
                .map_err(|e| e.to_string())
        })
    }
    fn reset(&self) -> BoxFuture<Result<(), String>> {
        let s = self.clone();
        Box::pin(async move { s.reset().await.map_err(|e| e.to_string()) })
    }
}

#[derive(Clone)]
pub struct GuardOptions {
    /// How long a successful check is trusted before the upstream is asked again.
    pub recheck_interval_ms: u64,
    /// Where the "db reset" line goes (defaults to stdout).
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
    /// Milliseconds clock (injectable for tests).
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// How the upstream's identity is read (injectable for tests).
    pub fetch_identity: IdentityFetcher,
}

impl GuardOptions {
    pub fn new(upstream: Upstream, recheck_interval_ms: u64) -> GuardOptions {
        GuardOptions {
            recheck_interval_ms,
            log: Arc::new(|m| println!("{m}")),
            now: Arc::new(now_millis),
            fetch_identity: Arc::new(move |url| {
                let upstream = upstream.clone();
                Box::pin(async move { fetch_chain_identity(&upstream, &url).await })
            }),
        }
    }
}

struct CacheEntry {
    identity: ChainIdentity,
    checked_at: i64,
    generation: u64,
}

struct FailureEntry {
    error: Unavailable,
    failed_at: i64,
}

struct Running {
    id: u64,
    generation: u64,
    check: Shared<BoxFuture<CheckResult>>,
}

#[derive(Default)]
struct State {
    cache: HashMap<String, CacheEntry>,
    failures: HashMap<String, FailureEntry>,
    running: HashMap<String, Running>,
    generation: u64,
    next_id: u64,
}

struct Inner {
    recheck_interval_ms: i64,
    failure_backoff_ms: i64,
    log: Arc<dyn Fn(&str) + Send + Sync>,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    fetch_identity: IdentityFetcher,
    state: Mutex<State>,
}

/// Keeps purgatory's db bound to the chain its upstream serves. Cheap to
/// clone (shared).
#[derive(Clone)]
pub struct ChainIdentityGuard {
    inner: Arc<Inner>,
}

impl ChainIdentityGuard {
    pub fn new(options: GuardOptions) -> ChainIdentityGuard {
        let interval = options.recheck_interval_ms as i64;
        ChainIdentityGuard {
            inner: Arc::new(Inner {
                recheck_interval_ms: interval,
                // A failed read is not retried for this long by cached
                // callers, so a rate-limited or down upstream is not asked
                // twice more per request.
                failure_backoff_ms: interval.min(1000),
                log: options.log,
                now: options.now,
                fetch_identity: options.fetch_identity,
                state: Mutex::new(State::default()),
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Forget what was learned about the upstream (one URL, or all): the
    /// next `ensure` asks the node again. Called after an upstream error and
    /// after an explicit db reset.
    pub fn invalidate(&self, target_url: Option<&str>) {
        let mut state = self.state();
        state.generation += 1;
        match target_url {
            None => state.cache.clear(),
            Some(url) => {
                state.cache.remove(url);
            }
        }
    }

    /// Resolve the upstream's identity and reconcile the db with it. `fresh`
    /// skips the cache (used before forwarding held transactions). Fails
    /// when the node cannot be asked.
    pub async fn ensure<S: IdentityStore + Clone>(
        &self,
        store: &S,
        target_url: &str,
        fresh: bool,
    ) -> CheckResult {
        let check = {
            let mut state = self.state();
            let now = (self.inner.now)();
            if !fresh {
                if let Some(cached) = state.cache.get(target_url)
                    && cached.generation == state.generation
                    && now - cached.checked_at < self.inner.recheck_interval_ms
                {
                    return Ok(ChainIdentityCheck {
                        identity: cached.identity.clone(),
                        reset: false,
                    });
                }
                if let Some(failure) = state.failures.get(target_url)
                    && now - failure.failed_at < self.inner.failure_backoff_ms
                {
                    return Err(failure.error.clone());
                }
            }

            // Concurrent callers share one check (one wipe), unless the
            // upstream was invalidated since it started: its answer may be
            // the old node's.
            match state.running.get(target_url) {
                Some(running) if running.generation == state.generation => running.check.clone(),
                _ => {
                    state.next_id += 1;
                    let id = state.next_id;
                    let generation = state.generation;
                    // A task of its own: the check runs to completion (a db
                    // wipe is never left half done) even if every caller
                    // goes away.
                    let guard = self.clone();
                    let url = target_url.to_string();
                    let task = tokio::spawn(
                        self.clone()
                            .check(store.clone(), url.clone(), generation, 0)
                            .then(move |result| async move {
                                let mut state = guard.state();
                                if state.running.get(&url).map(|r| r.id) == Some(id) {
                                    state.running.remove(&url);
                                }
                                result
                            }),
                    );
                    let check: BoxFuture<CheckResult> = Box::pin(task.map(|joined| {
                        joined.unwrap_or_else(|e| {
                            Err(Unavailable(format!("chain identity check failed: {e}")))
                        })
                    }));
                    let check = check.shared();
                    state.running.insert(
                        target_url.to_string(),
                        Running {
                            id,
                            generation,
                            check: check.clone(),
                        },
                    );
                    check
                }
            }
        };
        check.await
    }

    fn check<S: IdentityStore>(
        self,
        store: S,
        target_url: String,
        generation: u64,
        attempt: u32,
    ) -> BoxFuture<CheckResult> {
        Box::pin(async move {
            let identity = match (self.inner.fetch_identity)(target_url.clone()).await {
                Ok(identity) => identity,
                Err(error) => {
                    let mut state = self.state();
                    state.cache.remove(&target_url);
                    state.failures.insert(
                        target_url.clone(),
                        FailureEntry {
                            error: error.clone(),
                            failed_at: (self.inner.now)(),
                        },
                    );
                    return Err(error);
                }
            };
            let current_generation = {
                let mut state = self.state();
                state.failures.remove(&target_url);
                state.generation
            };

            // Invalidated while asking: the answer may be the replaced
            // node's. Never let it touch the db; ask again (bounded).
            if generation != current_generation && attempt < 3 {
                return self
                    .check(store, target_url, current_generation, attempt + 1)
                    .await;
            }

            let db_error = |e: String| Unavailable(format!("db error: {e}"));
            let current = identity.format();
            let stored = store.get_identity().await.map_err(db_error)?;
            let mut reset = false;
            match stored {
                // A db without a stored identity (new, just reset, or written
                // by an older purgatory) adopts the node's identity as is.
                None => store
                    .set_identity(current.clone())
                    .await
                    .map_err(db_error)?,
                Some(stored) if stored != current => {
                    // Claim the change first, so that of several checks
                    // sharing this db only one wipes it.
                    if store
                        .compare_and_set_identity(stored.clone(), current.clone())
                        .await
                        .map_err(db_error)?
                    {
                        store.reset().await.map_err(db_error)?;
                        store
                            .set_identity(current.clone())
                            .await
                            .map_err(db_error)?;
                        reset = true;
                        (self.inner.log)(&format!(
                            "chain identity changed ({stored} to {current}): db reset"
                        ));
                    }
                }
                Some(_) => {}
            }

            let mut state = self.state();
            if generation == state.generation {
                let checked_at = (self.inner.now)();
                state.cache.insert(
                    target_url,
                    CacheEntry {
                        identity: identity.clone(),
                        checked_at,
                        generation,
                    },
                );
            }
            Ok(ChainIdentityCheck { identity, reset })
        })
    }
}

/// One JSON-RPC call for the identity check; every failure is "unavailable".
async fn rpc_call(
    upstream: &Upstream,
    target_url: &str,
    method: &str,
    params: Value,
) -> Result<Value, Unavailable> {
    let body =
        serde_json::to_vec(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
            .expect("json");
    let response = upstream
        .post(target_url, body)
        .await
        .map_err(|e| Unavailable(format!("upstream {target_url} unreachable: {e}")))?;
    if !response.status.is_success() {
        return Err(Unavailable(format!(
            "upstream {target_url} answered {method} with {}",
            response.status_text()
        )));
    }
    let json: Value = serde_json::from_slice(&response.body).map_err(|_| {
        Unavailable(format!(
            "upstream {target_url} answered {method} with invalid JSON"
        ))
    })?;
    let error = json.get("error").filter(|e| !e.is_null());
    let result = json.get("result").filter(|r| !r.is_null());
    match (error, result) {
        (None, Some(result)) => Ok(result.clone()),
        (error, _) => {
            let message = error
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("no result");
            Err(Unavailable(format!(
                "upstream {target_url} failed {method}: {message}"
            )))
        }
    }
}

fn parse_chain_id(value: &Value) -> Option<u64> {
    const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
    let n = match value {
        Value::String(s) => match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            Some(hex) => u64::from_str_radix(hex, 16).ok()?,
            None => s.trim().parse::<u64>().ok()?,
        },
        Value::Number(n) => n.as_u64()?,
        _ => return None,
    };
    (n <= MAX_SAFE_INTEGER).then_some(n)
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".into(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    }
}

/// Ask the node for `eth_chainId` and block 0's hash, in parallel.
pub async fn fetch_chain_identity(
    upstream: &Upstream,
    target_url: &str,
) -> Result<ChainIdentity, Unavailable> {
    let (chain_id, genesis) = tokio::join!(
        rpc_call(upstream, target_url, "eth_chainId", json!([])),
        rpc_call(
            upstream,
            target_url,
            "eth_getBlockByNumber",
            json!(["0x0", false])
        ),
    );
    let (chain_id_value, genesis) = (chain_id?, genesis?);
    let hash = genesis
        .get("hash")
        .and_then(Value::as_str)
        .filter(|h| !h.is_empty());
    match (parse_chain_id(&chain_id_value), hash) {
        (Some(chain_id), Some(hash)) => Ok(ChainIdentity::new(chain_id, hash)),
        _ => Err(Unavailable(format!(
            "upstream {target_url} returned an unusable chain identity (chainId {}, genesis {})",
            js_string(Some(&chain_id_value)),
            js_string(genesis.get("hash"))
        ))),
    }
}

#[cfg(test)]
mod tests;
