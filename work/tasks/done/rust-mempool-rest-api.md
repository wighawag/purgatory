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

- [x] The whole acceptance suite passes against the Rust binary (`PURGATORY_CMD=target/release/purgatory pnpm test:acceptance`), and still against the TypeScript CLI.
- [x] Rust unit tests port the remaining cases of `packages/server/test/storage/mempool.test.ts` and `mempool/state.test.ts`.
- [x] A parity check (acceptance test or script) calls every route on both implementations with the same seeded state and diffs the JSON bodies (ignoring timestamps); no unexplained difference remains.
- [x] `cargo test`, `cargo fmt --check`, `cargo clippy -- -D warnings` pass.

## Blocked by

- `rust-transaction-intake`

## Prompt

Goal: complete server-side parity: the Rust purgatory exposes the same management API as the TypeScript one, so the dashboard, scripts and the acceptance suite work unchanged. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. Reference: `packages/server/src/api/{mempool,types}.ts`, `src/api/admin/index.ts`, `src/mempool/state.ts`, `src/storage/mempool.ts`.

The JSON shapes are a contract: a missing vs `null` field, or a number vs hex string, breaks clients silently. Run both implementations side by side to compare real responses (both CLIs take `--port`, `--db`, `--rpc-url`; use temp-dir dbs and an anvil started by you or by the test setup, and stop everything you start).

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): did intake land with the storage and manager seams this task extends? If not, stop and report.

Keep commands bounded. RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.

## Decisions

- Parity is checked by `test/parity/parity.test.ts` (`pnpm parity`): one scripted session of 80 steps (legacy, EIP-1559, EIP-2930, contract creation, below-minimum, weak and valid replacements, other chain, second sender, invalid input; then every `/api/mempool` and `/api/admin` route with their error cases, wrong methods and unknown routes) run against both implementations, each in front of its own fresh anvil, JSON bodies diffed with `createdAt`/`forwardedAt`/`droppedAt`/`oldestPendingAge`/`timestamp`/`genesisHash`/`version` ignored. Two differences remain, both explained in the test: the decode error text for invalid hex (viem vs alloy wording, same code and prefix) and `GET /api/admin/tx/hidden` with a hidden transaction (below).
- `GET /api/admin/tx/hidden` answers `{transactions: TransactionInfo[]}`. TypeScript serialized its internal objects there and failed with a 500 (`BigInt` is not JSON-serializable) as soon as any transaction was hidden, so it only ever worked for an empty list; the `TransactionInfo` shape is the one `/api/mempool/hidden` uses.
- `POST /api/admin/reset-db` is allowed unless `DEV` is `""`, `"0"` or `"false"` (as the task states); when refused it answers the TypeScript error shape (500, `errors` list, message `can only reset db in dev mode `). It invalidates the chain identity cache, as TypeScript did.
- Errors TypeScript produced through Hono's `onError` (invalid JSON body, `hashes` not an array, db errors) answer 500 `{success: false, errors: [{name, code: 5000, message}]}`, without the `cause`/`stack` TypeScript added in DEV mode.
- `POST /api/mempool/gas-price` reads `minGasPrice` as JavaScript `BigInt` does (decimal, `0x`/`0o`/`0b`, trimmed, empty string is 0, integral numbers, booleans) but REFUSES negative values with the usual 400 `Invalid gas price format`; TypeScript stored them and then answered `0x-5`.
- `POST /api/mempool/replacement-bump` stores and echoes the percentage as JavaScript prints numbers (`10`, not `10.0`; `12.5` stays `12.5`, read back as 12 like `parseInt`).
- Query parameters `limit`/`offset` are read with `parseInt` semantics (garbage or 0 means none), as TypeScript.
- When the upstream becomes unreachable while forwarding (`include`, `include-batch`, `flush`), the transaction stays pending and the answer is an "Upstream unavailable" failure: `include` answers 502, a batch or flush counts it as failed and goes on (rechecking the identity before the next one). TypeScript let the exception escape as a generic 500 for the whole request.
- `getNonceConflicts` was ported (as `get_nonce_conflicts`, with its three storage cases) although no route uses it: the dashboard computes conflicts client-side.
- The per-stage vitest filter is gone: the whole suite (56 cases) passes against both implementations, and `pnpm test:acceptance:rust` runs it against the release binary.
- Unit tests: the remaining 14 storage cases and 8 manager cases (`forceInclude`, `dropTransaction`, `flushPending`, with nonce order checked on what the fake node received), plus manager hide/restore, an integer gas price comparison case, `BigInt`/number formatting cases and the `DEV` refusal through the router (106 Rust tests).
