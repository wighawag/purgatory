---
title: 'Acceptance suite that drives a purgatory process over HTTP (proven against the TypeScript server)'
slug: acceptance-suite-out-of-process
spec: rust-rewrite
blockedBy: []
covers: [13]
---

## What to build

A top-level `test/` pnpm workspace package holding purgatory's API-level tests, rewritten to drive a real purgatory PROCESS over HTTP instead of calling `createServer().request(...)` in-process. It must be green against the current TypeScript CLI, so that it can later be pointed at the Rust binary unchanged.

- A harness that starts purgatory from a command given in `PURGATORY_CMD` (default: the built TypeScript CLI, `node platforms/nodejs/dist/cli.js`), on a free port, with `--db <file in a fresh temp dir>`, `--rpc-url <node>` and any extra args a test needs; waits until `/health` answers; captures stdout/stderr lines (the chain-identity tests assert on the `db reset` log line); stops the process (and its process group) after the test, and removes the temp dir.
- A test-side storage helper over the SAME SQLite file, using `node:sqlite` with a busy timeout, exposing the operations the current tests call on `MempoolStorage` (`updateStatus`, `getTransaction`, `getPendingTransactions`, `setAutoForward`, `setMinGasPrice`, `isAutoForward`, `getMinGasPrice`, state reads such as `chain_identity`, ...), implemented as plain SQL against the schema in `packages/server/src/schema/sql/db.sql`.
- Port `packages/server/test/api/mempool.test.ts`, `api/rpc.test.ts`, `chain/restart.test.ts` and `basic.test.ts` to it, keeping every case and its assertions. Move the shared fixtures they need (prool/anvil global setup, `utils/tx.ts`, `utils/data.ts`, `setup.ts`, `helpers.ts`, `chain/node.ts`) with them.
- The restart suite injects `recheckIntervalMs`. Add a hidden `--chain-recheck-interval-ms <ms>` option to the TypeScript CLI that passes `chainIdentity: {recheckIntervalMs}` to `createServer` (the option already exists on `ServerOptions`), so the suite can set it on the process.
- Logic-level suites (`storage/`, `mempool/`, `chain/guard.test.ts`) stay in `packages/server` for now; they are ported to Rust by later tasks and deleted with the TypeScript code.
- Add `test` to `pnpm-workspace.yaml`. Root scripts: `test:acceptance` runs the suite (building the TypeScript CLI first while it is the default); a way to run a single file is documented in `test/README.md`.

## Acceptance criteria

- [x] `pnpm test:acceptance` is green against the TypeScript CLI, with the same number of cases as the in-process suites it replaces (no case dropped or weakened).
- [x] `PURGATORY_CMD` selects the binary under test; the harness appends `--port`, `--db`, `--rpc-url` and per-test args itself.
- [x] Every database file is created in a temp dir made by the test and removed after it; nothing is written inside the repo; a check after the run asserts no `*.db` file appeared in the repo tree.
- [x] No purgatory or anvil process is left running after the suite (also on test failure).
- [x] The in-process copies of the ported suites are removed from `packages/server/test`; the remaining `packages/server` tests still pass.

## Blocked by

- None. Can start immediately.

## Prompt

Goal: make purgatory's API-level tests implementation-agnostic, so the same suite proves that a Rust rewrite behaves like the TypeScript server. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file.

Where to look: `packages/server/test/` (vitest, prool-managed anvil in `prool/globalSetup.ts`, port from `PURGATORY_TEST_RPC_PORT`), `packages/server/src/storage/mempool.ts` (the SQL each `MempoolStorage` method runs; mirror it in the test helper), `packages/server/src/schema/sql/db.sql`, `platforms/nodejs/src/cli.ts` (the CLI; `purgatory-core` must be built first: `pnpm --filter purgatory-core build`, then `pnpm --filter purgatory build`).

Run `pnpm install` at the repo root first. `anvil` is on PATH. Keep commands bounded (`timeout`), never leave processes behind (stop the whole process group), and never write db files into the repo.

FIRST, check this task against current reality (it is a launch snapshot and may have DRIFTED): do the files and options named here still exist with the assumed shape? If not, stop and report the discrepancy instead of building on a stale premise.

RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report (see `work/protocol/WORK-CONTRACT.md`, "Where a BUILDER's RATIONALE lives").

## Decisions

- One purgatory process per test case (started in `beforeEach`, stopped in `afterEach`), each on a fresh temp-dir db, because the in-process suites made a fresh db per case. Costs about 0.1 s per case with the TypeScript CLI; the whole suite (45 cases) runs in about 6 s.
- The process runs with a temp dir as its working directory and without `RPC_URL`/`DB` from the caller's environment, so neither a repo `.env` nor the developer's shell changes what is tested.
- Leftover processes have two backstops beyond `afterEach`: an `exit` hook in the worker, and a global setup (`test/harness/no-leftovers.ts`) that records every started process group in a temp registry and kills whatever is still recorded at the end of the run (verified with a deliberately failing test that never stopped its process).
- The "db reset" log assertions of the restart suite now filter the process output for lines starting with `chain identity changed (`; the startup line `chain identity: ...` is not counted. Same assertions, different capture channel.
- Fixtures (`prool`, `tx.ts`, `data.ts`, `setup.ts`, `helpers.ts`) were COPIED into `test/fixtures/`, not moved: the logic-level suites that stay in `packages/server` still import them. `chain/node.ts` was moved (only the restart suite used it). `helpers.ts` was reduced to `getChain` over `fetch`, dropping the `eip-1193` and `remote-procedure-call` dependencies; nothing else in it was used.
- `pnpm-workspace.yaml` gained an `allowBuilds` block (pnpm 11 refuses to run without one): `esbuild: true`, everything else `false`.
- `test:acceptance` always builds the TypeScript CLI first (`build:ts-cli`), even when `PURGATORY_CMD` points elsewhere; `pnpm --filter purgatory-acceptance test` skips that build (documented in `test/README.md`).
