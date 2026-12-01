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

- [ ] `cargo build --release`, `cargo test`, `cargo fmt --check` and `cargo clippy -- -D warnings` pass.
- [ ] Rust unit tests cover: schema setup is idempotent, `reset` restores the default state rows, a db file created by the TypeScript server (fixture created in a temp dir by the test) is read correctly, CLI precedence (flag > env > default).
- [ ] Acceptance cases for health and for plain forwarding of non-intercepted methods pass with `PURGATORY_CMD` pointing at the Rust binary (list which acceptance cases are expected to pass at this stage in `test/README.md` or a vitest filter, so the remaining failures are the expected ones only).
- [ ] The acceptance suite still passes fully against the TypeScript CLI.
- [ ] Tests write db files only in temp dirs and remove them.

## Blocked by

- `acceptance-suite-out-of-process`

## Prompt

Goal: start the Rust rewrite of purgatory with a binary that already behaves like the TypeScript server for everything except transaction interception, chain identity and the mempool REST API. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. The behavioural reference is the TypeScript code in `packages/server/src` and `platforms/nodejs/src/cli.ts` (snapshot `a296c6d`); when in doubt, read it and match it.

Use the crates the spec names (axum, tokio, tower-http, reqwest with rustls and default features off, rusqlite bundled, clap, dotenvy, tracing, serde). Keep the dependency set small: memory footprint is the point of the rewrite. Organise the crate so later tasks add modules (decoder, filters, chain identity, mempool API, static UI) without rewriting this one: config, storage, upstream client, rpc handler, http router.

The acceptance suite in `test/` (from `acceptance-suite-out-of-process`) is the parity gate. Run it against the Rust binary with `PURGATORY_CMD`. Keep shell commands bounded with `timeout`, stop any process you start, never write db files into the repo.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): did the acceptance harness land with `PURGATORY_CMD` and a temp-dir db as assumed? If not, stop and report.

RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.
