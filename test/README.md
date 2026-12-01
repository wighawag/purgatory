# purgatory acceptance suite

API-level tests that drive a real purgatory PROCESS over HTTP. They do not import any purgatory code, so the same suite runs against any implementation of the CLI.

## Run

From the repo root:

```sh
pnpm test:acceptance
```

This builds the TypeScript CLI (the default implementation under test) and runs every test file.

To run against another binary, set `PURGATORY_CMD` to the command that starts it (relative paths are resolved from the repo root):

```sh
PURGATORY_CMD=target/release/purgatory pnpm test:acceptance
# or, without rebuilding the TypeScript CLI:
PURGATORY_CMD=target/release/purgatory pnpm --filter purgatory-acceptance test
```

To run a single file (or filter by test name), pass vitest arguments to the package script:

```sh
pnpm --filter purgatory-acceptance test api/rpc.test.ts
pnpm --filter purgatory-acceptance test chain/restart.test.ts -t "new chain id"
```

## How it works

- `harness/purgatory.ts` starts `PURGATORY_CMD` with `--port <free port> --db <temp dir>/purgatory.db --rpc-url <node>` plus the args a test adds, in its own process group, with a temp dir as working directory (no `.env` from the repo is read). It waits for `/health`, captures stdout/stderr lines (`output`), and `stop()` kills the process group and removes the temp dir.
- `harness/storage.ts` opens the SAME SQLite file with `node:sqlite` (busy timeout 5 s) so a test can seed settings and check what the server stored. It is plain SQL against the purgatory schema; the server must therefore read settings from the db on every request.
- `fixtures/prool` starts the shared anvil (port `PURGATORY_TEST_RPC_PORT`, default 5051). `fixtures/node.ts` is a replaceable anvil (port `PURGATORY_TEST_NODE_PORT`, default 5052) for the chain-identity restart tests.
- Global setup `harness/no-db-in-repo.ts` fails the run if a `*.db` file appeared in the repo tree; `harness/no-leftovers.ts` kills any purgatory a crashed worker left running.

## Hidden CLI option

`--chain-recheck-interval-ms <ms>` sets how long a chain identity check is trusted (default 2000). The restart tests use it; it is not shown in `--help`.

## Rust binary, stage by stage

While the Rust rewrite is in progress, `pnpm test:acceptance:rust-stage` (root) builds `target/release/purgatory` and runs only the cases expected to pass at the current stage (`test:rust-stage` in `test/package.json`, a vitest file and name filter); `pnpm test:acceptance:rust` runs the whole suite against it.

| Stage (task)                     | Cases expected to pass against the Rust binary                                                                                                                                                                                                                                                                                                                                                               |
| -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `rust-server-skeleton-and-proxy` | `basic.test.ts`, `api/health.test.ts`, `api/rpc.test.ts` "pass-through methods" and "error handling"                                                                                                                                                                                                                                                                                                         |
| `rust-chain-identity-guard`      | adds the `chain/restart.test.ts` cases that seed rows directly: "checks the chain identity on start", "starts without a reachable node", "wipes seeded rows ...", "reports a reset from check-chain-identity ...". The six other restart cases all send a transaction first (`eth_sendRawTransaction`) and wait for `rust-transaction-intake`; the include/flush parts of them need `rust-mempool-rest-api`. |
| `rust-transaction-intake`        | all of `api/rpc.test.ts`, and the restart case "refuses a transaction signed for another chain than the node". The five remaining restart cases switch auto-forward off through `/api/mempool/auto-forward` and include/flush through the mempool API: they wait for `rust-mempool-rest-api`.                                                                                                                |
