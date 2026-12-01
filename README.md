# Purgatory

A local mempool proxy for Ethereum development: it sits between your dApp (or wallet, or scripts) and your dev node, holds the transactions sent with `eth_sendRawTransaction`, and lets you inspect, include, drop, hide or replace them before they reach the node.

Purgatory is a single native binary (Rust) with a web dashboard built in. It uses about 9 MB of memory, so running one per project is cheap.

```
┌─────────────────┐     ┌─────────────────┐     ┌─────────────────┐
│   Your dApp     │────▶│    purgatory    │────▶│  Ethereum node  │
│                 │     │   (port 2000)   │     │  (port 8545)    │
└─────────────────┘     └─────────────────┘     └─────────────────┘
                              │
                              ▼
                        ┌───────────┐
                        │  SQLite   │
                        └───────────┘
```

## Install

```sh
npm i -g purgatory      # installs the native binary for your platform
purgatory --help
```

The npm package installs only the binary for your platform (a `purgatory-<os>-<cpu>` package). Its `purgatory` command replaces itself with that binary on Linux and macOS, so no Node process stays around: a running purgatory is just the native process (about 9 MB). `npx purgatory` works too, but `npx` (like `npm run`) keeps npm itself running as the parent, about 95 MB more; for something that stays up, install it (globally, or as a dev dependency and call `node_modules/.bin/purgatory`).

Prebuilt binaries (Linux x86_64/arm64, macOS x86_64/arm64, Windows x86_64) are also attached to each [GitHub release](https://github.com/wighawag/purgatory/releases). To build from source: see [Development](#development).

## Usage

```
purgatory [--port 2000] [--rpc-url <url>] [--db <sqlite.db>]

Options:
  -p, --port <port>     port to listen on [default: 2000]
      --db <sqlite.db>  path to sqlite db file (default: $DB, else in memory)
      --rpc-url <url>   RPC URL for the Ethereum node to proxy to (default: $RPC_URL, else http://localhost:8545)
      --reset-db        whether to reset the db
  -h, --help            Print help
  -V, --version         Print version
```

Then point your dApp at `http://localhost:2000` instead of the node, and open the dashboard at `http://localhost:2000/ui/`.

Purgatory listens on all interfaces. `--db` accepts a plain path or a `file:` URL; an existing database written by the TypeScript version of purgatory keeps working (same schema).

### Environment variables

Read from the environment, then from `.env.local` and `.env` in the working directory (the real environment wins, command line flags win over all):

| Variable  | Meaning                                                                                                     |
| --------- | ----------------------------------------------------------------------------------------------------------- |
| `RPC_URL` | the upstream node, when `--rpc-url` is not given                                                            |
| `DB`      | the database (path, `file:` URL, or `:memory:`), when `--db` is not given                                   |
| `DEV`     | `POST /api/admin/reset-db` is refused when `DEV` is `""`, `0` or `false`; allowed otherwise (including unset) |

## JSON-RPC

`POST /` and `POST /rpc` take standard Ethereum JSON-RPC requests (one request per call; batches are refused with `-32600 Invalid Request`). Every method is forwarded to the upstream node and its answer returned as is, except:

- **`eth_sendRawTransaction`**: the transaction is decoded (legacy, EIP-2930, EIP-1559, and 4844/7702 envelopes), its sender recovered, validated, checked against the minimum gas price and, in replacement mode, against the replacement bump. It is then held in the local mempool; with auto-forward on (the default) it is forwarded at once and marked `forwarded`. The answer is the transaction hash (or the node's answer when forwarded).
- **`eth_getTransactionByHash`**: a transaction held locally (pending, not hidden) is answered in the node's format, with null block fields; anything else is asked to the node.
- **`eth_getTransactionCount`** with `pending`: the node's count, extended by the nonces held locally that follow it without a gap.

When the upstream cannot be reached, a forwarded request answers a JSON-RPC error `-32603 Upstream unavailable: ...` with HTTP 502. An upstream HTTP error answers `-32603 Upstream error: <status> <text>`.

### Chain identity

The database belongs to one chain. Purgatory reads the upstream's identity (`eth_chainId` and block 0's hash) on start, before handling RPC requests and before forwarding held transactions, and stores it in `MempoolState` under `chain_identity`. The answer is cached for 2 seconds and asked again after any upstream error, so a node replaced while purgatory runs is followed without restarting purgatory. Forwarding held transactions (`include`, `include-batch`, `flush`) always asks the node first, uncached.

When the node turns out to serve another chain (another chain id, or the same id with a new genesis, as every anvil or hardhat restart is), purgatory wipes its database exactly as `--reset-db` does: held transactions, history and the mempool settings (auto-forward, minimum gas price, replacement mode) go back to their defaults. It prints `chain identity changed (<old> to <new>): db reset` and stores the new identity. A database with no stored identity (new, or written by an older purgatory) adopts the node's identity as is. Transactions signed for another chain id than the node's are refused, and never forwarded.

When the node's identity cannot be read, `eth_sendRawTransaction` and forwarding held transactions fail (`Upstream unavailable`, HTTP 502) and held transactions stay held; other requests go to the node as before.

With a persistent `--db`, `--reset-db` is therefore only needed to wipe a database on purpose.

## REST API

Responses are `{"success": true, "data": ...}` or `{"success": false, "error": "..."}`. Wei amounts are `0x` hex strings, timestamps unix seconds.

| Method | Endpoint                          | Description                                                                         |
| ------ | --------------------------------- | ----------------------------------------------------------------------------------- |
| GET    | `/api/mempool/state`              | settings: `minGasPrice`, `autoForward`, `replacementEnabled`, `minReplacementBump`   |
| POST   | `/api/mempool/gas-price`          | `{minGasPrice}` (decimal or `0x` wei)                                               |
| POST   | `/api/mempool/auto-forward`       | `{enabled}`                                                                         |
| POST   | `/api/mempool/replacement-mode`   | `{enabled}`: node-like replacement (off: several transactions may share a nonce)    |
| POST   | `/api/mempool/replacement-bump`   | `{percent}` (0 to 1000)                                                             |
| GET    | `/api/mempool/stats`              | counts by status, unique senders, oldest pending age                                |
| GET    | `/api/mempool/pending`            | pending transactions (`?from=`, `?limit=`, `?offset=`)                              |
| GET    | `/api/mempool/history`            | every status (`?status=`, `?limit=` default 50, `?offset=`)                         |
| GET    | `/api/mempool/tx/:hash`           | one transaction (404 when unknown)                                                  |
| GET    | `/api/mempool/sender/:address`    | pending transactions of a sender, by nonce                                          |
| POST   | `/api/mempool/include/:hash`      | forward a held transaction now                                                      |
| POST   | `/api/mempool/drop/:hash`         | drop a pending transaction (`{reason}` optional); it stays in the history           |
| POST   | `/api/mempool/include-batch`      | `{hashes}`                                                                          |
| POST   | `/api/mempool/drop-batch`         | `{hashes, reason?}`                                                                 |
| POST   | `/api/mempool/flush`              | forward every pending transaction, sender by sender in nonce order                  |
| DELETE | `/api/mempool/clear`              | delete every pending transaction (the history stays)                                |
| POST   | `/api/mempool/hide/:hash`         | hide a transaction (kept in the db, left out of lists and of JSON-RPC answers)       |
| POST   | `/api/mempool/restore/:hash`      | show a hidden transaction again                                                     |
| GET    | `/api/mempool/hidden`             | hidden transactions (`?address=`)                                                   |
| POST   | `/api/admin/check-chain-identity` | check the upstream's chain identity now (wipes the db on a change)                  |
| POST   | `/api/admin/reset-db`             | wipe the db (see `DEV`)                                                             |
| POST   | `/api/admin/setup-db`             | create missing tables (idempotent)                                                  |
| POST   | `/api/admin/tx/hide`              | `{hash}`                                                                            |
| POST   | `/api/admin/tx/restore`           | `{hash}`                                                                            |
| GET    | `/api/admin/tx/hidden`            | `{transactions}` (`?address=`)                                                      |
| GET    | `/health`                         | `{status, timestamp, version}`                                                      |
| GET    | `/health/upstream`                | the upstream's chain id, or 503                                                     |

## Dashboard

`GET /ui/` (and `GET /`, which redirects there) serves the dashboard, built into the binary: stats, mempool settings, the pending and history lists with include, drop and hide, nonce-conflict highlighting, hidden transactions with restore, flush all and clear pending. It refreshes itself (transactions every 2 s, stats and settings every 5 s).

## Footprint

Measured on Linux x86_64 with `pnpm footprint` (`scripts/footprint.sh`: release binary, in-memory db, 10,000 requests to `/ui/` and `/api/mempool/pending`):

|                              | Rust binary | TypeScript version (Node 24, `purgatory@0.0.8`) |
| ---------------------------- | ----------- | ----------------------------------------------- |
| RSS at idle                  | 8.4 to 8.9 MB | about 108 MB                                    |
| RSS after 10,000 requests    | 10.7 to 10.8 MB | about 165 MB                                    |
| install size                 | 6.8 MB      | about 113 MB of `node_modules`                  |

## Changes from the TypeScript version

The Rust binary keeps the CLI, the JSON-RPC behaviour, the REST API and the SQLite schema. What differs:

- An unreachable upstream on a forwarded JSON-RPC method answers a JSON-RPC error (`-32603 Upstream unavailable: ...`) with HTTP 502, not a generic 500. The same holds when forwarding a held transaction (`include` answers 502; a batch or a flush counts it as failed and goes on).
- `GET /` redirects to `/ui/` (it answered `hello world`); the `/setup` route and the htmx dashboard's `/ui/partials/*` and `/ui/actions/*` routes are gone.
- `POST /api/admin/reset-db` is allowed unless `DEV` is `""`, `0` or `false`; `--reset-db` always resets.
- The default upstream is `http://localhost:8545` (the npm package of the TypeScript version effectively defaulted to `http://localhost:8546` through its bundled `.env.default`).
- `GET /api/admin/tx/hidden` answers `TransactionInfo` objects (the TypeScript version failed with a 500 as soon as a transaction was hidden).
- A negative minimum gas price is refused (400).
- File databases are switched to SQLite's WAL journal mode.
- The Cloudflare Worker version and the typed Hono client are gone.

## Development

Requirements: Rust (the toolchain is pinned by `rust-toolchain.toml`), Node.js 22+ with pnpm, and [`anvil`](https://getfoundry.sh) for the tests.

```sh
pnpm install
pnpm build            # dashboard (web/) then cargo build --release
pnpm verify           # format check, lint (clippy, svelte-check), build, tests
```

- `crates/purgatory`: the server (axum, rusqlite, alloy). `cargo test` runs its unit tests.
- `web/`: the dashboard (SvelteKit, shadcn-svelte, Tailwind), see [web/README.md](web/README.md) for its dev loop (`pnpm web:dev` with hot reload against a running purgatory, or `pnpm web:build:watch` + `cargo run`).
- `test/`: the acceptance suite, which drives a purgatory process over HTTP; see [test/README.md](test/README.md). `pnpm test:acceptance` runs it against `target/release/purgatory` (set `PURGATORY_CMD` for another binary). It starts anvil on port 5051, and on 5052 for the tests that restart a node behind purgatory (`PURGATORY_TEST_RPC_PORT` / `PURGATORY_TEST_NODE_PORT` move them).
- `pnpm start` opens a zellij session with anvil, the dashboard build in watch mode and `cargo run`.
- `pnpm format` / `pnpm format:check`: prettier for `web/` and `test/`, `cargo fmt`.

## Release

Releases are built by [cargo-dist](https://opensource.axo.dev/cargo-dist/) (config in `dist-workspace.toml`, workflow in `.github/workflows/release.yml`, generated by `dist generate`). Pushing a version tag builds the binaries for every target (each build runner first builds `web/`, see `.github/build-setup.yml`) and creates the GitHub release with the archives and checksums. Then `.github/workflows/publish-npm.yml` assembles the npm packages from those archives (`scripts/npm-packages.mjs`: one `purgatory-<os>-<cpu>` package per platform with the binary, and `purgatory`, which depends on them as optional dependencies) and publishes them, platform packages first.

Publishing uses npm Trusted Publishing (OIDC): there is no `NPM_TOKEN` secret.

One-time setup:

1. Create the platform packages as placeholders so they can get a trusted publisher: `npm login`, then `scripts/npm-bootstrap.sh` (publishes `0.0.0` of `purgatory-linux-x64`, `purgatory-linux-arm64`, `purgatory-darwin-x64`, `purgatory-darwin-arm64`, `purgatory-windows-x64`; skips existing ones). If npm refuses a name, set `"npm": false` on that platform in `npm/platforms.json` (its users then download the binary from the GitHub release; the `purgatory` command tells them so) or pick another name there.
2. On npmjs.com, for each of those five packages and for `purgatory`, add a GitHub Actions trusted publisher: repository `wighawag/purgatory`, workflow `release.yml` (the workflow the tag runs). The publish happens in `publish-npm.yml`, which `release.yml` calls; if npm refuses the publish, add a second trusted publisher with workflow `publish-npm.yml`.

To publish a version (a human step):

1. Bump `version` in `crates/purgatory/Cargo.toml` (it continues the npm line: `0.1.1` is the first native release after the TypeScript `0.0.x`; `0.1.0` and `1.0.0` were used by an older package of the same name in 2017 and can never be published again), run `cargo build` so `Cargo.lock` follows, and commit.
2. Optionally check what will be built: `dist plan` (install `dist` from the [cargo-dist releases](https://github.com/axodotdev/cargo-dist/releases)).
3. Tag and push the tag: `git tag v0.1.1 && git push origin v0.1.1`.
4. Watch the `Release` workflow; when it is green the GitHub release and `npm i purgatory@0.1.1` are live.

After changing `dist-workspace.toml` or upgrading cargo-dist, run `dist generate` and commit the regenerated workflow (`dist plan` fails while it is out of date). CI (`.github/workflows/ci.yml`) runs `pnpm verify` on every push and pull request.

## License

MIT
