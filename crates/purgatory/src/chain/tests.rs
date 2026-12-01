//! Port of `packages/server/test/chain/guard.test.ts` (the guard cases; the
//! "in the server" cases are in `server_tests.rs`).

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::config::DbLocation;

fn a() -> ChainIdentity {
    ChainIdentity::new(31337, "0xaaaa")
}
fn a_new_genesis() -> ChainIdentity {
    ChainIdentity::new(31337, "0xbbbb")
}
fn b() -> ChainIdentity {
    ChainIdentity::new(31338, "0xaaaa")
}

#[derive(Clone)]
struct Harness {
    upstream: Arc<Mutex<Result<ChainIdentity, String>>>,
    fetches: Arc<AtomicUsize>,
    clock: Arc<AtomicI64>,
    logs: Arc<Mutex<Vec<String>>>,
}

impl Harness {
    fn new() -> Harness {
        Harness {
            upstream: Arc::new(Mutex::new(Ok(a()))),
            fetches: Arc::new(AtomicUsize::new(0)),
            clock: Arc::new(AtomicI64::new(1_000_000)),
            logs: Arc::new(Mutex::new(vec![])),
        }
    }

    fn guard(&self) -> ChainIdentityGuard {
        let (upstream, fetches, clock, logs) = (
            self.upstream.clone(),
            self.fetches.clone(),
            self.clock.clone(),
            self.logs.clone(),
        );
        ChainIdentityGuard::new(GuardOptions {
            recheck_interval_ms: 2000,
            now: Arc::new(move || clock.load(Ordering::SeqCst)),
            log: Arc::new(move |m| logs.lock().unwrap().push(m.to_string())),
            fetch_identity: Arc::new(move |_url| {
                fetches.fetch_add(1, Ordering::SeqCst);
                // the node answers now; let concurrent callers pile up meanwhile
                let answer = upstream.lock().unwrap().clone();
                Box::pin(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    answer.map_err(Unavailable)
                })
            }),
        })
    }

    fn set_upstream(&self, answer: Result<ChainIdentity, &str>) {
        *self.upstream.lock().unwrap() = answer.map_err(str::to_string);
    }
    fn fetches(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }
    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }
    fn logs(&self) -> Vec<String> {
        self.logs.lock().unwrap().clone()
    }
}

async fn storage() -> Storage {
    let s = Storage::open(&DbLocation::Memory).unwrap();
    s.setup().await.unwrap();
    s
}

async fn add_held_transaction(s: &Storage, hash: &'static str) {
    s.with(move |c| {
        c.execute(
            "INSERT INTO PendingTransactions (hash, raw_tx, from_address, to_address, nonce, gas_price, gas_limit, value, data, chain_id, tx_type, status, created_at)
             VALUES (?, '0x00', '0x70997970c51812dc3a010c7d01b50e0d17dc79c8', '0x3c44cdddb6a900fa2b585dd299e03d12fa4293bc', 0, '1', '21000', '0', NULL, 31337, 'legacy', 'pending', 1)",
            [hash],
        )
    })
    .await
    .unwrap();
}

async fn count(s: &Storage, sql: &'static str) -> i64 {
    s.with(move |c| c.query_row(sql, [], |r| r.get(0)))
        .await
        .unwrap()
}

async fn pending(s: &Storage) -> i64 {
    count(
        s,
        "SELECT COUNT(*) FROM PendingTransactions WHERE status = 'pending' AND deleted_at IS NULL",
    )
    .await
}

async fn identity(s: &Storage) -> Option<String> {
    s.get_state(keys::CHAIN_IDENTITY).await.unwrap()
}

#[tokio::test]
async fn adopts_the_node_identity_on_a_db_that_has_none_keeping_its_rows() {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    add_held_transaction(&s, "0x01").await;
    let check = g.ensure(&s, "url", false).await.unwrap();
    assert_eq!(
        check,
        ChainIdentityCheck {
            identity: a(),
            reset: false
        }
    );
    assert_eq!(identity(&s).await.as_deref(), Some("31337:0xaaaa"));
    assert_eq!(pending(&s).await, 1);
    assert!(h.logs().is_empty());
}

#[tokio::test]
async fn keeps_the_db_while_the_identity_is_unchanged() {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    g.ensure(&s, "url", false).await.unwrap();
    add_held_transaction(&s, "0x01").await;
    h.advance(5000);
    let check = g.ensure(&s, "url", false).await.unwrap();
    assert!(!check.reset);
    assert_eq!(h.fetches(), 2);
    assert_eq!(pending(&s).await, 1);
    assert!(h.logs().is_empty());
}

#[tokio::test]
async fn caches_the_identity_for_the_recheck_interval() {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    g.ensure(&s, "url", false).await.unwrap();
    h.advance(1999);
    g.ensure(&s, "url", false).await.unwrap();
    assert_eq!(h.fetches(), 1);
    h.advance(1);
    g.ensure(&s, "url", false).await.unwrap();
    assert_eq!(h.fetches(), 2);
}

#[tokio::test]
async fn asks_the_node_again_when_fresh_is_requested() {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    g.ensure(&s, "url", false).await.unwrap();
    g.ensure(&s, "url", true).await.unwrap();
    assert_eq!(h.fetches(), 2);
}

async fn wipes_like_reset_db(next: ChainIdentity) {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    g.ensure(&s, "url", false).await.unwrap();
    add_held_transaction(&s, "0x01").await;
    s.with(|c| {
        c.execute(
            "UPDATE PendingTransactions SET status = 'forwarded', forwarded_at = 1 WHERE hash = '0x01'",
            [],
        )
    })
    .await
    .unwrap();
    add_held_transaction(&s, "0x02").await;
    s.set_state(keys::AUTO_FORWARD, "false".into())
        .await
        .unwrap();

    h.set_upstream(Ok(next.clone()));
    h.advance(2000);
    let check = g.ensure(&s, "url", false).await.unwrap();

    assert_eq!(
        check,
        ChainIdentityCheck {
            identity: next.clone(),
            reset: true
        }
    );
    assert_eq!(
        count(&s, "SELECT COUNT(*) FROM PendingTransactions").await,
        0
    );
    // settings back to their defaults, as after --reset-db
    assert_eq!(
        s.get_state(keys::AUTO_FORWARD).await.unwrap().as_deref(),
        Some("true")
    );
    assert_eq!(identity(&s).await, Some(next.format()));
    assert_eq!(
        h.logs(),
        vec![format!(
            "chain identity changed (31337:0xaaaa to {}): db reset",
            next.format()
        )]
    );
}

#[tokio::test]
async fn wipes_the_db_like_reset_db_on_a_new_genesis_on_the_same_id() {
    wipes_like_reset_db(a_new_genesis()).await;
}

#[tokio::test]
async fn wipes_the_db_like_reset_db_on_a_new_chain_id() {
    wipes_like_reset_db(b()).await;
}

#[tokio::test]
async fn throws_and_forgets_the_cache_when_the_node_cannot_be_asked() {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    g.ensure(&s, "url", false).await.unwrap();
    h.set_upstream(Err("connection refused"));
    let error = g.ensure(&s, "url", true).await.unwrap_err();
    assert_eq!(error.0, "connection refused");
    // within the recheck interval, yet asked again once the failure backoff
    // (1s) is over: the error dropped the cache
    h.set_upstream(Ok(a_new_genesis()));
    h.advance(1000);
    let check = g.ensure(&s, "url", false).await.unwrap();
    assert!(check.reset);
    assert_eq!(h.fetches(), 3);
}

#[tokio::test]
async fn does_not_ask_a_failing_node_again_within_the_failure_backoff_unless_fresh() {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    h.set_upstream(Err("429"));
    assert_eq!(g.ensure(&s, "url", false).await.unwrap_err().0, "429");
    h.advance(999);
    assert_eq!(g.ensure(&s, "url", false).await.unwrap_err().0, "429");
    assert_eq!(h.fetches(), 1);
    assert_eq!(g.ensure(&s, "url", true).await.unwrap_err().0, "429");
    assert_eq!(h.fetches(), 2);
}

#[tokio::test]
async fn does_not_serve_a_check_started_before_an_invalidation() {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    g.ensure(&s, "url", false).await.unwrap();
    let old = {
        let (g, s) = (g.clone(), s.clone());
        tokio::spawn(async move { g.ensure(&s, "url", true).await })
    };
    // let the older check ask the node (it gets the old node's answer)
    while h.fetches() < 2 {
        tokio::task::yield_now().await;
    }
    // the node is replaced while that check is in flight
    h.set_upstream(Ok(a_new_genesis()));
    g.invalidate(Some("url"));
    let after = g.ensure(&s, "url", true).await.unwrap();
    // the older check asks again instead of using the old node's answer
    assert_eq!(old.await.unwrap().unwrap().identity, a_new_genesis());
    assert_eq!(h.fetches(), 4);
    assert_eq!(after.identity, a_new_genesis());
    assert_eq!(identity(&s).await.as_deref(), Some("31337:0xbbbb"));
    assert_eq!(h.logs().len(), 1);
    // and the older answer did not refill the cache
    let cached = g.ensure(&s, "url", false).await.unwrap();
    assert_eq!(cached.identity, a_new_genesis());
}

// A store whose read of the identity is stale (another isolate changed it
// just after this guard read it).
#[derive(Clone)]
struct StaleRead(Storage);

impl IdentityStore for StaleRead {
    fn get_identity(&self) -> BoxFuture<Result<Option<String>, String>> {
        Box::pin(async { Ok(Some("31337:0xaaaa".to_string())) })
    }
    fn set_identity(&self, value: String) -> BoxFuture<Result<(), String>> {
        self.0.set_identity(value)
    }
    fn compare_and_set_identity(
        &self,
        expected: String,
        value: String,
    ) -> BoxFuture<Result<bool, String>> {
        self.0.compare_and_set_identity(expected, value)
    }
    fn reset(&self) -> BoxFuture<Result<(), String>> {
        IdentityStore::reset(&self.0)
    }
}

#[tokio::test]
async fn does_not_wipe_again_a_db_another_guard_already_moved_to_the_new_chain() {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    g.ensure(&s, "url", false).await.unwrap();
    // another isolate saw the change first: wiped, stored the new identity
    // and accepted a transaction on the new chain
    s.reset().await.unwrap();
    s.set_state(keys::CHAIN_IDENTITY, "31337:0xbbbb".into())
        .await
        .unwrap();
    add_held_transaction(&s, "0x01").await;

    h.set_upstream(Ok(a_new_genesis()));
    let check = g.ensure(&StaleRead(s.clone()), "url", true).await.unwrap();

    assert_eq!(
        check,
        ChainIdentityCheck {
            identity: a_new_genesis(),
            reset: false
        }
    );
    assert_eq!(pending(&s).await, 1);
    assert!(h.logs().is_empty());
}

#[tokio::test]
async fn shares_one_check_between_concurrent_callers() {
    let h = Harness::new();
    let g = h.guard();
    let s = storage().await;
    g.ensure(&s, "url", false).await.unwrap();
    h.set_upstream(Ok(a_new_genesis()));
    h.advance(2000);
    let (c1, c2, c3) = tokio::join!(
        g.ensure(&s, "url", false),
        g.ensure(&s, "url", false),
        g.ensure(&s, "url", false),
    );
    assert_eq!(h.fetches(), 2);
    assert_eq!(
        [c1.unwrap().reset, c2.unwrap().reset, c3.unwrap().reset],
        [true, true, true]
    );
    assert_eq!(h.logs().len(), 1);
}

#[test]
fn chain_id_parsing() {
    assert_eq!(parse_chain_id(&json!("0x7a69")), Some(31337));
    assert_eq!(parse_chain_id(&json!("31337")), Some(31337));
    assert_eq!(parse_chain_id(&json!(1)), Some(1));
    assert_eq!(parse_chain_id(&json!("0x20000000000000")), None);
    assert_eq!(parse_chain_id(&json!("nope")), None);
    assert_eq!(parse_chain_id(&json!(null)), None);
}
