---
title: 'Rewrite purgatory as a single Rust binary with an embedded Svelte dashboard'
slug: rust-rewrite
---

> Launch snapshot: records intent at creation, NOT maintained. Current truth: `docs/adr/` (decisions) + the code; remaining work: `work/tasks/` tasks. (The technical-detail sections below are trimmed once the work is tasked; they move into tasks/ADRs and this spec settles to Problem / Solution / User Stories / Out of Scope.)

## Problem Statement

Purgatory is a local development tool: an Ethereum JSON-RPC proxy that holds `eth_sendRawTransaction` transactions in a local mempool so a developer can inspect, include, drop, hide or replace them before they reach the node. It is typically started once per project dev stack, often several at a time on one machine.

The current implementation is a Node.js process (Hono + `@hono/node-server` + `@libsql/client` + `viem`). Measured on Node 24 with the published `purgatory@0.0.8`: about 108 MB RSS at idle and about 165 MB after a few thousand dashboard requests (the live heap stays at about 18 MB after GC; the rest is the Node runtime, `viem` (~34 MB), `@libsql/client` (~25 MB) and `@hono/node-server` (~15 MB), plus V8 heap growth that is never returned). In dev mode (`tsx watch`) it is about 330 MB across three processes. The installed package also pulls about 113 MB of `node_modules`. For a tool meant to sit in every dev stack, that cost multiplies and has already contributed to memory pressure on the developer's machine.

The codebase also carries template residue it does not use: a Cloudflare Worker platform and a `platforms/` + `packages/server` split inherited from `template-agnostic-server`, a typed Hono client export, and dummy routes. None of these are needed.

## Solution

Rewrite purgatory as one native Rust binary that keeps the same external behaviour (CLI, JSON-RPC proxy semantics, REST API, chain-identity guard, SQLite schema) and serves a new dashboard built as a static SvelteKit app embedded in the binary. Expected footprint: roughly 5 to 15 MB RSS and a single-digit-MB to ~20 MB binary, with instant startup and no `node_modules`.

The existing TypeScript API-level test suite is turned into an out-of-process acceptance suite that drives a purgatory process over HTTP. It is first proven against the current TypeScript server, then used as the parity gate for the Rust server. Users keep installing with `npm i purgatory` / `npx purgatory`, via a cargo-dist generated npm package that installs the right prebuilt binary.

The reference for "same external behaviour" is the TypeScript implementation at commit `a296c6d` (`packages/server` + `platforms/nodejs`), which includes the chain-identity work.

## User Stories

1. As a developer, I want to run `purgatory --rpc-url <url> --port <port>` exactly as today, so that my existing scripts and dev stacks keep working.
2. As a developer, I want purgatory to use around 10 MB of memory instead of 100+ MB, so that running one per project does not strain my machine.
3. As a developer, I want `npm i purgatory` / `npx purgatory` to keep working and install a native binary, so that adopting the Rust version needs no change on my side.
4. As a developer, I want my existing `--db` SQLite files to keep working with the Rust version, so that I do not lose held transactions or settings when upgrading.
5. As a dApp, I want `eth_sendRawTransaction` sent to purgatory to be decoded, validated, filtered and held (or auto-forwarded) exactly as today, so that my app behaves identically against the Rust version.
6. As a dApp, I want `eth_getTransactionByHash` to return a locally held pending transaction in node format, and `eth_getTransactionCount` with `pending` to account for locally held nonces, so that wallets and libraries see a consistent pending state.
7. As a dApp, I want every other JSON-RPC method forwarded transparently to the upstream node, so that purgatory is a drop-in RPC endpoint on `POST /` and `POST /rpc`.
8. As a developer, I want the chain-identity guard (chain id + genesis hash, cached 2 s, rechecked after upstream errors, db wiped when the node serves another chain, other-chain transactions refused and never forwarded) to behave exactly as today, so that restarting my local node never leaves stale transactions behind.
9. As a developer, I want the full REST API under `/api/mempool/*` and `/api/admin/*` with the same paths, methods, status codes and JSON shapes, so that my tooling and tests that use it keep working.
10. As a developer, I want `/health` and `/health/upstream` to keep working, so that my health checks keep working.
11. As a developer, I want a modern dashboard at `/ui` (stats, mempool settings, pending/history transaction list with include/drop/hide, hidden transactions with restore, flush and clear, nonce-conflict highlighting, live refresh), so that I can manage the mempool visually.
12. As a developer, I want the dashboard served from the binary itself with no extra process or files, so that it works wherever the binary runs.
13. As a maintainer, I want the API-level tests to run against a real purgatory process, so that the same suite proves parity of the TypeScript and Rust versions and keeps guarding the Rust one afterwards.
14. As a maintainer, I want the TypeScript server, the Cloudflare Worker platform, the typed Hono client and the template residue removed once parity is reached, so that there is one implementation to maintain.
15. As a maintainer, I want one `verify` command that formats-checks, builds and tests everything (web, Rust, acceptance), so that a green tree has one meaning.
16. As a maintainer, I want release builds for the main platforms produced by cargo-dist (GitHub release + npm installer package), so that publishing is a tag away (the actual publishing stays a human step).

### Autonomy notes

- `humanOnly`: not set. The tasking and building are agent-doable; only the act of publishing a release (tokens, tags, npm) is human, and it is out of scope here.
- `needsAnswers`: not set. The forks found while writing this spec were resolved at launch; the judgement calls are stated in the tasks that implement them.

## Implementation and testing detail

Moved at tasking time: what to build is in the tasks this spec produced (`work/tasks/`, `spec: rust-rewrite`), and the durable why is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`.

## Out of Scope

- Publishing a release (tags, npm token, GitHub release): a human step after this work.
- New proxy features (batch JSON-RPC, websockets, multiple upstreams).
- A Cloudflare Worker version.
- Keeping a TypeScript client package for the API.

## Further Notes

- The memory measurements and the analysis behind this spec come from an interactive session on 2026-12-01 (probe in `/tmp/purg-mem`, not kept).
