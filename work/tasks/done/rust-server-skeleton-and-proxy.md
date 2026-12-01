---
title: 'Rust server skeleton: CLI, SQLite schema, health, CORS and transparent JSON-RPC forwarding'
slug: rust-server-skeleton-and-proxy
spec: rust-rewrite
blockedBy: [acceptance-suite-out-of-process]
covers: [1, 4, 7, 10]
---

## What to build

The first runnable Rust `purgatory` binary: a thin vertical path from CLI to HTTP to SQLite to the upstream node, without transaction interception yet.

- Cargo workspace at the repo root, crate `crates/purgatory` (binary `purgatory`), `rust-toolchain.toml` pinning stable (with `rustfmt` and `clippy` components). Release profile: `lto`, `codegen-units = 1`, `strip`.
- CLI (`clap`): `-p/--port` (default `2000`, what the TypeScript code does; the README's "8545" is wrong and is corrected by the retire task), `--db` (default from `DB` env, else in-memory; accepts a `file:` prefix), `--rpc-url` (else `RPC_URL` env, else `http://localhost:8545`), `--reset-db`, hidden `--chain-recheck-interval-ms` (accepted and stored; used by the chain-identity task). `.env` then `.env.local` loaded from the working directory if present (`dotenvy`); real env wins. Listens on all interfaces.
- Storage module (`rusqlite`, `bundled`): one connection behind a mutex, blocking work off the async runtime; WAL + busy timeout for file dbs; `setup` runs the exact statements of `packages/server/src/schema/sql/db.sql` (embed that SQL; same tables, columns, indexes and default `MempoolState` rows); `reset` runs `drop.sql` then `db.sql`. An existing TypeScript-created db file opens and works unchanged. Mempool settings and transactions are read from the database on every request, never cached in memory (the acceptance suite writes to the same file from another connection and expects the server to see it; the only in-memory state allowed later is the chain-identity cache).
- HTTP (`axum`): `GET /health` (`status`, `timestamp` ISO string, `version` = crate version), `GET /health/upstream` (same responses and 503 cases as TypeScript), permissive CORS with the same allowed headers/methods/max-age as `packages/server/src/index.ts`.
- JSON-RPC on `POST /` and `POST /rpc`: same validation errors as `packages/server/src/api/rpc.ts` (`-32700` 400, `-32600` 400, missing `RPC_URL` `-32603` 500; a batch (JSON array) request is rejected as today with `-32600` Invalid Request, id `null`, HTTP 400, since batches stay unsupported); every method forwarded to the upstream with the upstream JSON returned as is; upstream HTTP error gives `-32603` "Upstream error: <status> <text>"; unreachable upstream gives `-32603` "Upstream unavailable: ..." with HTTP 502 (a deliberate change from TypeScript's generic 500, which is a framework error object rather than JSON-RPC). Interception and the chain-identity gate come in later tasks; leave a clear seam for them in the RPC handler.
- Startup prints the same lines as `platforms/nodejs/src/cli.ts` (minus the chain-identity line, added by the next task), ending with `Server is running on http://localhost:<port>` and the RPC target.
- Root script to build the binary (`cargo build --release`) and to run the acceptance suite against it: `PURGATORY_CMD=target/release/purgatory pnpm test:acceptance`.

## Acceptance criteria

- [x] `cargo build --release`, `cargo test`, `cargo fmt --check` and `cargo clippy -- -D warnings` pass.
- [x] Rust unit tests cover: schema setup is idempotent, `reset` restores the default state rows, a db file created by the TypeScript server (fixture created in a temp dir by the test) is read correctly, CLI precedence (flag > env > default).
- [x] Acceptance cases for health and for plain forwarding of non-intercepted methods pass with `PURGATORY_CMD` pointing at the Rust binary (list which acceptance cases are expected to pass at this stage in `test/README.md` or a vitest filter, so the remaining failures are the expected ones only).
- [x] The acceptance suite still passes fully against the TypeScript CLI.
- [x] Tests write db files only in temp dirs and remove them.

## Blocked by

- `acceptance-suite-out-of-process`

## Prompt

Goal: start the Rust rewrite of purgatory with a binary that already behaves like the TypeScript server for everything except transaction interception, chain identity and the mempool REST API. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. The behavioural reference is the TypeScript code in `packages/server/src` and `platforms/nodejs/src/cli.ts` (snapshot `a296c6d`); when in doubt, read it and match it.

Use the crates the spec names (axum, tokio, tower-http, reqwest with rustls and default features off, rusqlite bundled, clap, dotenvy, tracing, serde). Keep the dependency set small: memory footprint is the point of the rewrite. Organise the crate so later tasks add modules (decoder, filters, chain identity, mempool API, static UI) without rewriting this one: config, storage, upstream client, rpc handler, http router.

The acceptance suite in `test/` (from `acceptance-suite-out-of-process`) is the parity gate. Run it against the Rust binary with `PURGATORY_CMD`. Keep shell commands bounded with `timeout`, stop any process you start, never write db files into the repo.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): did the acceptance harness land with `PURGATORY_CMD` and a temp-dir db as assumed? If not, stop and report.

RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.

## Decisions

- The crate is a library plus a thin `main.rs`: `config`, `storage`, `upstream`, `rpc`, `health`, `cors`, `server`, `time`. Later modules plug into `server::App` (shared state) and the seam in `rpc::handle`.
- Runtime is tokio `current_thread`; SQLite calls run on the blocking pool behind one `std::sync::Mutex<Connection>`. Smaller footprint than a multi-thread runtime, and the db is serialized by the mutex anyway.
- The schema SQL is COPIED into `crates/purgatory/src/schema/{db,drop}.sql` now (the crate owns it from the start) rather than included from `packages/server`; it is byte-identical to the TypeScript copy. `setup` runs it with `execute_batch`; `reset` runs drop + setup in one SQLite transaction.
- File dbs are switched to WAL with a 5 s busy timeout. The journal mode is persisted in the file; libsql and `node:sqlite` both open WAL files, so the db stays usable by the TypeScript version.
- Configuration is resolved by a pure function (`Config::try_resolve(args, env)`) instead of clap's `env` attribute, so precedence is unit-testable without mutating the process environment. Empty values (`RPC_URL=""`) count as unset, as the TypeScript `||` chain did. The environment is `.env` < `.env.local` < real environment, all from the working directory.
- Default `--rpc-url` is `http://localhost:8545` as the task states. Note: the published TypeScript CLI effectively defaulted to `http://localhost:8546` because it loaded its packaged `.env.default` (`RPC_URL=http://localhost:8546`, `DEV=true`); the Rust binary ships no such file. The README task must state the real default.
- `--reset-db` always resets (it is an explicit flag); the TypeScript CLI went through `/api/admin/reset-db`, which only worked because its `.env.default` set `DEV=true`.
- Startup output reproduces the TypeScript lines verbatim, including the debug-looking `true` / `{"success":true}` after `setting up db...`, because scripts may wait on them.
- Listening on all interfaces binds `[::]` and `0.0.0.0` (the second bind is skipped when the IPv6 socket is dual-stack), so `localhost` works whether it resolves to `::1` or `127.0.0.1`.
- CORS is a small custom middleware reproducing Hono's `cors({origin: '*', credentials: true, ...})` exactly (the request `Origin` is reflected, `Vary: Origin`, every `OPTIONS` answered 204), instead of `tower-http`'s `CorsLayer`, which refuses wildcard origin with credentials. Compared header by header against the TypeScript server.
- Forwarded responses are passed through as the upstream's bytes (validated as JSON), not re-serialized. An upstream answering non-JSON is treated as unavailable (`-32603 Upstream unavailable: ...`, HTTP 502); TypeScript threw a generic 500 there. The HTTP client ignores `HTTP(S)_PROXY` (as Node's fetch does) and has a 10 s connect timeout.
- Unknown routes and wrong methods answer `404 Not Found` as text, as Hono did (axum would answer 405 for a wrong method).
- `/health` `version` is the crate version (TypeScript hard-coded `0.1.0`).
- Added acceptance cases that pass on both implementations: `api/health.test.ts` (5 cases: health shape, upstream ok, upstream unreachable 503, CORS preflight and response headers) and two in `api/rpc.test.ts` (batch refused with `-32600`/`null` id/400; JSON-RPC on `/`). The suite is 52 cases, all green against the TypeScript CLI. The stage filter is `test:rust-stage` (14 cases green against the Rust binary), documented in `test/README.md`.
- Crate version starts at `0.0.9` (the current npm `purgatory` package version); the distribution task bumps it.
