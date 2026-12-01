---
title: 'Rust chain-identity guard: db keyed by chain id + genesis hash'
slug: rust-chain-identity-guard
spec: rust-rewrite
blockedBy: [rust-server-skeleton-and-proxy]
covers: [8]
---

## What to build

A faithful port of `ChainIdentityGuard` (`packages/server/src/chain/identity.ts`) into the Rust server, wired at the same places as in TypeScript.

- Fetch identity: `eth_chainId` and `eth_getBlockByNumber ["0x0", false]` in parallel; same "upstream unavailable" error cases and messages; genesis hash lowercased; stored as `<chainId>:<genesisHash>` under `MempoolState.chain_identity`.
- Guard semantics: per-URL cache valid for the recheck interval (default 2000 ms, overridable by the hidden `--chain-recheck-interval-ms`), failure backoff of `min(interval, 1000)` ms, a generation counter bumped by `invalidate`, concurrent callers sharing one in-flight check, a check started before an `invalidate` never filling the cache and being re-asked (bounded to 3 attempts), `fresh` checks skipping the cache. On a stored identity that differs: compare-and-set the key first, then reset the db exactly as `--reset-db` does, store the new identity, and print `chain identity changed (<old> to <new>): db reset` to stdout. A db without a stored identity adopts the node's.
- Wiring: startup check after `--reset-db` (prints `chain identity: <id>:<hash>` or `chain identity not checked yet (<error>); it will be on the first request`); every JSON-RPC request runs `ensure` before handling (failure: `-32603` "Upstream unavailable: ..." HTTP 502); any upstream transport or HTTP error invalidates the guard; `POST /api/admin/check-chain-identity` (fresh check; `{success, identity, reset}` or `{success:false, error}` 502; 500 when `RPC_URL` missing).
- The transaction-level uses (refusing other-chain transactions, fresh checks before include/flush) are added by the tasks that build those paths, using this guard's API (`ensure(fresh)` returning the identity).

## Acceptance criteria

- [x] Rust unit tests port every case of `packages/server/test/chain/guard.test.ts`, with an injectable clock and identity fetcher like the TypeScript options.
- [x] The `chain/restart` acceptance suite passes against the Rust binary, except cases that need transaction intake (`eth_sendRawTransaction`) or the mempool API, which the following tasks enable; list those explicitly.
- [x] Health and forwarding acceptance cases still pass; the suite still passes fully against the TypeScript CLI.
- [x] `cargo test`, `cargo fmt --check`, `cargo clippy -- -D warnings` pass.

## Blocked by

- `rust-server-skeleton-and-proxy`

## Prompt

Goal: give the Rust purgatory the same chain-identity protection as the TypeScript one: a local dev node restarted behind purgatory (new anvil/hardhat run, same chain id, new genesis) must wipe purgatory's db instead of leaving stale transactions. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. Also read the README's "Chain identity" section. The reference is `packages/server/src/chain/identity.ts`, its wiring in `src/api/rpc.ts`, `src/api/admin/index.ts`, `src/rpc/proxy.ts`, `src/setup.ts`, and `platforms/nodejs/src/cli.ts`; tests in `packages/server/test/chain/`.

Port the semantics exactly, including the subtle ones (generation counter, shared in-flight check, failure backoff, compare-and-set before wiping); they exist because of real races found in review. Use tokio primitives (e.g. a mutex-protected map of shared futures or a per-URL `tokio::sync` structure); keep it in its own module with an interface the transaction tasks can call.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): does the Rust crate have the seams the skeleton task promised (config with the recheck interval, storage with state get/set/compare-and-set and reset, an upstream client with an error hook, an RPC handler seam)? If not, stop and report.

Keep commands bounded, stop processes you start, temp-dir dbs only. RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.

## Decisions

- When the guard cannot read the node's identity, only `eth_sendRawTransaction` is refused (`-32603 Upstream unavailable: ...`, HTTP 502); every other JSON-RPC request goes on (and is forwarded). This is the TypeScript behaviour pinned by the `guard.test.ts` case "refuses a transaction, but lets reads through", which the task asks to port; the task's "every JSON-RPC request runs `ensure` ... failure: 502" is read as "runs `ensure`, and a failure is a 502 for the transaction path".
- Each check runs as its own tokio task, shared by concurrent callers through a `futures_util` `Shared` future, and removes itself from the running map when it completes. Like a JavaScript promise it runs to completion even if every caller goes away (an HTTP client disconnecting mid-wipe cannot leave the db reset without its identity). Alternative considered: a lazily polled shared future, which a dropped request could stop half way.
- The guard talks to the db through an `IdentityStore` trait (implemented by `Storage`) so the "stale read from another isolate" case can be ported with a fake store, as TypeScript subclassed `MempoolStorage`.
- Options mirror the TypeScript ones (`recheck_interval_ms`, `log`, `now`, `fetch_identity`); `AppState::with_guard_options` lets server-level tests inject them. The identity reads go straight through `Upstream::post`, so they never trigger the upstream error hook (as in TypeScript, where `rpcCall` used `fetch` directly).
- A db error inside a check is reported as `Unavailable("db error: ...")` (TypeScript let the exception become a generic 500).
- `fetch_chain_identity` accepts the chain id as a hex or decimal string (or a JSON number) and refuses values above 2^53 - 1, matching `Number(...)` + `Number.isSafeInteger`.
- The "in the server" guard cases are Rust tests over the router (`tower::ServiceExt::oneshot`) with a tiny in-test fake node instead of anvil; the refusal case sends a dummy `0x00` raw transaction, since the gate refuses before decoding.
- Four acceptance cases were added to `chain/restart.test.ts` that exercise the guard through the process WITHOUT transaction intake (rows seeded through the test storage helper's new `insertTransaction`): identity checked and printed on start, startup with the node down then checked on first request, wipe of seeded rows on a new genesis, and `check-chain-identity` reporting `reset: true`. They pass on both implementations (56 cases on TypeScript, 18 in the Rust stage filter).
