---
title: 'Rust mempool and admin REST API with response-shape parity'
slug: rust-mempool-rest-api
spec: rust-rewrite
blockedBy: [rust-transaction-intake]
covers: [9]
---

## What to build

Every route of `packages/server/src/api/mempool.ts` and `packages/server/src/api/admin/index.ts` in the Rust server, with the same methods, paths, query parameters, request bodies, status codes and JSON bodies. After this task the Rust binary passes the whole acceptance suite.

- `/api/mempool`: `GET state`, `POST gas-price`, `POST auto-forward`, `POST replacement-mode`, `POST replacement-bump`, `GET stats`, `GET pending`, `GET history`, `GET tx/:hash`, `GET sender/:address`, `POST include/:hash`, `POST drop/:hash`, `POST include-batch`, `POST drop-batch`, `POST flush`, `DELETE clear`, `POST hide/:hash`, `POST restore/:hash`, `GET hidden`.
- `/api/admin`: `POST reset-db` (allowed unless `DEV` is `""`, `0` or `false`: the shipped `.env.default` set `DEV=true`, so it was effectively always allowed), `POST setup-db`, `POST tx/hide`, `POST tx/restore`, `GET tx/hidden` (`check-chain-identity` already exists).
- Manager operations ported from `src/mempool/state.ts`: `forwardTransaction`, `forceInclude` (fresh chain-identity check unless one is passed in, re-read after the check, other-chain refusal), `dropTransaction`, `hideTransaction`, `restoreTransaction`, `flushPending` (one fresh check, per-sender nonce order, `{forwarded, failed}`, all counted failed when the upstream is unavailable).
- Response serialization: the `ApiResponse` wrapper and `TransactionInfo` / `MempoolStateInfo` / `MempoolStatsInfo` shapes of `src/api/types.ts`; fields `undefined` in TypeScript are OMITTED (`skip_serializing_if`), `null` fields stay `null`; wei values as `0x` hex; timestamps unix seconds. Compare against the TypeScript server's real output for each route, not only against the type definitions.
- Remaining storage queries (`queryTransactions` with status/hidden/from/min/max gas/limit/offset, `getHiddenTransactions`, `getStats`, `clearPending`, `removeTransaction`, `getNonceConflicts` if anything still needs it).

## Acceptance criteria

- [ ] The whole acceptance suite passes against the Rust binary (`PURGATORY_CMD=target/release/purgatory pnpm test:acceptance`), and still against the TypeScript CLI.
- [ ] Rust unit tests port the remaining cases of `packages/server/test/storage/mempool.test.ts` and `mempool/state.test.ts`.
- [ ] A parity check (acceptance test or script) calls every route on both implementations with the same seeded state and diffs the JSON bodies (ignoring timestamps); no unexplained difference remains.
- [ ] `cargo test`, `cargo fmt --check`, `cargo clippy -- -D warnings` pass.

## Blocked by

- `rust-transaction-intake`

## Prompt

Goal: complete server-side parity: the Rust purgatory exposes the same management API as the TypeScript one, so the dashboard, scripts and the acceptance suite work unchanged. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. Reference: `packages/server/src/api/{mempool,types}.ts`, `src/api/admin/index.ts`, `src/mempool/state.ts`, `src/storage/mempool.ts`.

The JSON shapes are a contract: a missing vs `null` field, or a number vs hex string, breaks clients silently. Run both implementations side by side to compare real responses (both CLIs take `--port`, `--db`, `--rpc-url`; use temp-dir dbs and an anvil started by you or by the test setup, and stop everything you start).

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): did intake land with the storage and manager seams this task extends? If not, stop and report.

Keep commands bounded. RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.
