# purgatory acceptance suite

API-level tests that drive a real purgatory PROCESS over HTTP: JSON-RPC proxying, transaction intake, the REST API, chain identity (with a node restarted behind purgatory), health, CORS and the embedded dashboard (including a headless-browser smoke test). They import no purgatory code.

## Run

Build first (the dashboard is embedded at compile time), then run:

```sh
pnpm build             # web build, then cargo build --release
pnpm test:acceptance   # from the repo root
```

`PURGATORY_CMD` selects the command under test (default `target/release/purgatory`; relative paths are resolved from the repo root). The harness appends `--port`, `--db`, `--rpc-url` and the per-test args itself:

```sh
PURGATORY_CMD="target/debug/purgatory" pnpm test:acceptance
```

To run a single file (or filter by test name), pass vitest arguments to the package script:

```sh
pnpm --filter purgatory-acceptance test api/rpc.test.ts
pnpm --filter purgatory-acceptance test chain/restart.test.ts -t "new chain id"
```

Requirements: `anvil` on `PATH`; for `ui/dashboard.test.ts`, Playwright's Chromium (`pnpm --filter purgatory-acceptance exec playwright install chromium` if it is not installed yet).

## How it works

- `harness/purgatory.ts` starts `PURGATORY_CMD` with `--port <free port> --db <temp dir>/purgatory.db --rpc-url <node>` plus the args a test adds, in its own process group, with a temp dir as working directory (no `.env` from the repo is read). It waits for `/health`, captures stdout/stderr lines (`output`), and `stop()` kills the process group and removes the temp dir.
- `harness/storage.ts` opens the SAME SQLite file with `node:sqlite` (busy timeout 5 s) so a test can seed settings and rows and check what the server stored. It is plain SQL against the purgatory schema; the server therefore reads settings from the db on every request.
- `fixtures/prool` starts the shared anvil (port `PURGATORY_TEST_RPC_PORT`, default 5051). `fixtures/node.ts` is a replaceable anvil (port `PURGATORY_TEST_NODE_PORT`, default 5052) for the chain-identity restart tests.
- Global setup `harness/no-db-in-repo.ts` fails the run if a `*.db` file appeared in the repo tree; `harness/no-leftovers.ts` kills any purgatory a crashed worker left running.

## History

This suite was first proven against the TypeScript implementation (52 to 56 cases, all green), then used as the parity gate for the Rust rewrite, together with a route-by-route JSON diff of both implementations (`test/parity`, removed with the TypeScript code). See `work/tasks/done/` for each step.

## Hidden CLI option

`--chain-recheck-interval-ms <ms>` sets how long a chain identity check is trusted (default 2000). The restart tests use it; it is not shown in `--help`.
