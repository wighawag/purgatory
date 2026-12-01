---
title: 'Rust transaction intake: decode, validate, filter, hold or forward; local pending answers'
slug: rust-transaction-intake
spec: rust-rewrite
blockedBy: [rust-chain-identity-guard]
covers: [5, 6]
---

## What to build

The heart of purgatory in Rust: intercept the three JSON-RPC methods the TypeScript server intercepts, with identical results.

- Decoder (alloy): raw hex to EIP-2718 envelope; hash = keccak256 of the raw bytes; sender recovered from the signature; addresses lowercased; nonce, gas limit, value, data (`null` when absent, as TypeScript), chain id (absent for pre-EIP-155 legacy); type classification exactly as `packages/server/src/mempool/decoder.ts` (`maxFeePerGas` present means `eip1559`, which also covers 4844/7702 envelopes; else access list means `eip2930`; else `legacy`). Same validation errors (`validateTransaction`) and the same `Failed to decode transaction: ...` error code `-32000`.
- Filters (`src/mempool/filters.ts`): minimum gas price on the effective gas price, replacement mode with the configurable bump (`existing * (100 + bump) / 100`, existing price = `maxFeePerGas` else `gasPrice`), marking the replaced transaction `replaced` with `Replaced by <hash>`; same rejection messages.
- `eth_sendRawTransaction` (`src/mempool/state.ts` `processTransaction`): decode, validate, chain-identity check (other-chain transactions refused with `Transaction is for chain X, upstream is chain Y`; guard failure gives `-32603` "Upstream unavailable: ..."), settings read from the db, filters, insert with the `ON CONFLICT(hash) DO UPDATE` revive semantics of `MempoolStorage.addTransaction`, then forward if auto-forward is on (status `forwarded` on success) or return the hash.
- `eth_getTransactionByHash`: a locally held pending, non-hidden transaction answered in node format exactly as `src/api/rpc.ts` builds it (hex fields, null block fields, EIP-1559 fields and chain id only when present, type `0x0`/`0x1`/`0x2`); otherwise forwarded.
- `eth_getTransactionCount` with `pending`: node count plus contiguous locally held nonces, same algorithm as `src/api/rpc.ts`; otherwise forwarded.
- Storage queries needed here (`getTransactionsBySender`, `getTransaction`, `addTransaction`, `updateStatus`) with the same SQL semantics (hidden excluded, ordering, lowercase addresses, decimal strings for wei amounts).

## Acceptance criteria

- [ ] Rust unit tests port every case of `packages/server/test/mempool/decoder.test.ts`, `filters.test.ts`, and the `processTransaction` / intake cases of `mempool/state.test.ts` and `storage/mempool.test.ts` that this task's code covers (the rest go with the REST API task); test transactions are signed in Rust with the same test keys.
- [ ] The `api/rpc` acceptance suite passes fully against the Rust binary, and the `chain/restart` cases that only need intake now pass too.
- [ ] Earlier acceptance cases still pass; the suite still passes fully against the TypeScript CLI.
- [ ] `cargo test`, `cargo fmt --check`, `cargo clippy -- -D warnings` pass.

## Blocked by

- `rust-chain-identity-guard`

## Prompt

Goal: make the Rust purgatory hold and release transactions exactly like the TypeScript one, so dApps and wallets see no difference. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. Reference code: `packages/server/src/mempool/{decoder,filters,state}.ts`, `src/api/rpc.ts`, `src/storage/mempool.ts`; tests in `packages/server/test/{mempool,storage,api}/`.

Use alloy crates with minimal features (`alloy-consensus`, `alloy-eips`, `alloy-primitives`, `k256` for recovery; add `alloy-signer-local` only as a dev-dependency for signing test transactions). Store wei amounts as decimal strings and compare gas prices with the same SQL `CAST(... AS INTEGER)` semantics as TypeScript where SQL does the comparison. Wei values above i64 in Rust code must use `U256`/`u128`, never truncate.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): does the chain-identity guard expose `ensure(fresh)` returning the identity, and the RPC handler the interception seam? If not, stop and report.

Keep commands bounded, stop processes you start, temp-dir dbs only. RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.
