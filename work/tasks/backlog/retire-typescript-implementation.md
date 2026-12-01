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

- [ ] `pnpm verify` passes from a clean checkout after `pnpm install` (web build included).
- [ ] No TypeScript server code, Cloudflare files or changesets remain; `git grep -n "hono\|libsql\|purgatory-core"` finds nothing outside lockfile history notes.
- [ ] The footprint script runs and reports idle RSS under 20 MB and under 40 MB after the burst; if a target is missed, the report says by how much and why, and the task does not paper over it.
- [ ] README matches the actual CLI (`purgatory --help`) and routes.

## Blocked by

- `svelte-dashboard-embedded`

## Prompt

Goal: finish the cut-over: one implementation, one gate, honest docs and measured numbers. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. The changed behaviours the README must state are listed above, and each earlier task's done record (`work/tasks/done/`) carries its `## Decisions`, which the README must also reflect.

This task deletes a lot. Before deleting, confirm each removed capability is covered by the Rust crate and its tests or is listed as removed in the spec; a capability that is neither is a drift finding to report, not something to delete silently.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): does the whole acceptance suite pass against the Rust binary, and is the dashboard embedded? If not, stop and report.

Keep commands bounded, stop processes you start, temp-dir dbs only. RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.
