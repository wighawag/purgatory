---
title: 'Retire the TypeScript implementation; one verify gate; README; measured footprint'
slug: retire-typescript-implementation
spec: rust-rewrite
blockedBy: [svelte-dashboard-embedded]
covers: [2, 14, 15]
---

## What to build

Make the Rust binary the only implementation and leave the repo in its end-state layout.

- Delete `packages/server` (including its remaining logic-level tests, now ported to Rust), `platforms/nodejs`, `platforms/cf-worker`, the `sql2ts`/`js2ts`/`css2ts` helpers, the Hono typed client, `.changeset/`, and any dependency or workspace entry only they used. Keep the SQL schema as the Rust crate's own file.
- The acceptance suite defaults `PURGATORY_CMD` to the Rust release binary; its README explains how to run it.
- `pnpm-workspace.yaml` lists only `web` and `test`. Root `package.json`: remove the scripts of the deleted packages (`cf-worker:dev`, `nodejs:dev`, `server:dev`, `deploy:cf`, `start:nodejs`, `release`, `prepublishOnly`) and dev dependencies only they used (`@changesets/cli`, ...). Scripts: `build` (web build, then `cargo build --release`), `test` (cargo test, then the acceptance suite), `format` / `format:check` (prettier for `web/` and `test/`, `cargo fmt`), `lint` (`cargo clippy -- -D warnings`), `verify` = format check, then lint, then build, then test.
- Zellij layouts (`zellij.kdl`, `zellij-nodejs.kdl`) replaced by one layout for the new dev loop (web build watch + `cargo run`, or `vite dev` with the API proxy).
- README rewritten: what purgatory is, install (`npm i -g purgatory` / `npx purgatory` via the native package, or the GitHub release binaries), CLI options with the correct default port (`2000`), environment variables (`RPC_URL`, `DB`, `DEV`), the JSON-RPC behaviour, chain identity, REST API table, dashboard, development, release (pointing at the cargo-dist flow), and the changed behaviours listed in the spec (unreachable upstream on forwarded methods is a JSON-RPC error with HTTP 502; `GET /` redirects to `/ui/`; removed `/setup` and `/ui/partials|actions` routes; `reset-db` allowed unless `DEV` is `""`/`0`/`false`).
- A footprint script (e.g. `scripts/footprint.sh`) that starts the release binary with an in-memory db, records RSS at idle, sends 10,000 requests to `/ui/` and `/api/mempool/pending`, records RSS again, reports binary size, and stops the process. The README states the numbers measured on this machine next to the TypeScript ones from the spec.

## Acceptance criteria

- [x] `pnpm verify` passes from a clean checkout after `pnpm install` (web build included).
- [x] No TypeScript server code, Cloudflare files or changesets remain; `git grep -n "hono\|libsql\|purgatory-core"` finds nothing outside lockfile history notes.
- [x] The footprint script runs and reports idle RSS under 20 MB and under 40 MB after the burst; if a target is missed, the report says by how much and why, and the task does not paper over it.
- [x] README matches the actual CLI (`purgatory --help`) and routes.

## Blocked by

- `svelte-dashboard-embedded`

## Prompt

Goal: finish the cut-over: one implementation, one gate, honest docs and measured numbers. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. The changed behaviours the README must state are listed above, and each earlier task's done record (`work/tasks/done/`) carries its `## Decisions`, which the README must also reflect.

This task deletes a lot. Before deleting, confirm each removed capability is covered by the Rust crate and its tests or is listed as removed in the spec; a capability that is neither is a drift finding to report, not something to delete silently.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): does the whole acceptance suite pass against the Rust binary, and is the dashboard embedded? If not, stop and report.

Keep commands bounded, stop processes you start, temp-dir dbs only. RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.

## Decisions

- Coverage check before deleting: every route, the CLI, chain identity and the schema are in the Rust crate with unit and acceptance tests (tasks 2 to 5); the htmx dashboard is replaced (task 6); `GET /` (hello world), `/setup`, the Cloudflare Worker and the typed Hono client are listed as removed in the spec. The TypeScript logic-level tests (`storage/`, `mempool/`, `chain/guard.test.ts`) were ported case by case to Rust before. Nothing was found that is neither covered nor listed as removed.
- The parity check `test/parity` was deleted with the TypeScript code: it needs both implementations, and its result (no unexplained difference) is recorded in `work/tasks/done/rust-mempool-rest-api.md`.
- Measured footprint (this machine, Linux x86_64, `pnpm footprint`, three runs): RSS 8.4 to 8.9 MB at idle, 10.7 to 10.8 MB after 10,000 requests to `/ui/` and `/api/mempool/pending`, binary 6.8 MB (stripped, LTO, dashboard embedded). Both targets (under 20 MB and 40 MB) are met with a wide margin. The script sends the requests with `curl --parallel` (32 at a time) from a generated config file, so it needs only `curl`, and it refuses to start when its port is taken.
- License: the repo is MIT (root `LICENSE`, the TypeScript packages); the crate and `web/` had been marked `AGPL-3.0-only` by mistake in earlier tasks and are now `MIT`.
- Root scripts: `build` (web build, then `cargo build --release`), `test` (`cargo test`, web unit tests, then the acceptance suite, which needs the release binary, hence `verify` builds before testing), `format`/`format:check` (prettier for `web/` and `test/`, `cargo fmt`), `lint` (`cargo clippy --all-targets -- -D warnings`, then `svelte-check`, which is the web part of linting), `verify` = format check, lint, build, test. Kept `start`/`stop` (zellij) with the new single `zellij.kdl` (anvil, `web:build:watch`, `cargo run`), and their dev dependencies (`cross-var`, `ldenv`, `zellij-launcher`); `@changesets/cli` is gone.
- `pnpm-workspace.yaml` lists `web` and `test`; `allowBuilds` keeps only `esbuild`.
- The acceptance suite defaults `PURGATORY_CMD` to `target/release/purgatory`; the dashboard cases are no longer skipped for the TypeScript CLI. `test/README.md` explains building first.
- README rewritten for the Rust binary: install (npm and GitHub releases, which the distribution task provides), the actual `--help`, environment variables, JSON-RPC behaviour, chain identity, the REST API table (every route, checked against `server.rs` and `api.rs`), dashboard, footprint next to the TypeScript numbers, the list of changed behaviours (from the `## Decisions` of tasks 2 to 6), development and release.
- `purgatory.html` at the repo root (a standalone style page, unrelated to the server) is left alone.
