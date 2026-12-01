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

- [x] Rust unit tests port every case of `packages/server/test/mempool/decoder.test.ts`, `filters.test.ts`, and the `processTransaction` / intake cases of `mempool/state.test.ts` and `storage/mempool.test.ts` that this task's code covers (the rest go with the REST API task); test transactions are signed in Rust with the same test keys.
- [x] The `api/rpc` acceptance suite passes fully against the Rust binary, and the `chain/restart` cases that only need intake now pass too.
- [x] Earlier acceptance cases still pass; the suite still passes fully against the TypeScript CLI.
- [x] `cargo test`, `cargo fmt --check`, `cargo clippy -- -D warnings` pass.

## Blocked by

- `rust-chain-identity-guard`

## Prompt

Goal: make the Rust purgatory hold and release transactions exactly like the TypeScript one, so dApps and wallets see no difference. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. Reference code: `packages/server/src/mempool/{decoder,filters,state}.ts`, `src/api/rpc.ts`, `src/storage/mempool.ts`; tests in `packages/server/test/{mempool,storage,api}/`.

Use alloy crates with minimal features (`alloy-consensus`, `alloy-eips`, `alloy-primitives`, `k256` for recovery; add `alloy-signer-local` only as a dev-dependency for signing test transactions). Store wei amounts as decimal strings and compare gas prices with the same SQL `CAST(... AS INTEGER)` semantics as TypeScript where SQL does the comparison. Wei values above i64 in Rust code must use `U256`/`u128`, never truncate.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): does the chain-identity guard expose `ensure(fresh)` returning the identity, and the RPC handler the interception seam? If not, stop and report.

Keep commands bounded, stop processes you start, temp-dir dbs only. RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.

## Decisions

- The decoder reproduces viem's `parseTransaction` field semantics, not just the classification rule: a field whose RLP value is empty (zero) counts as ABSENT. Consequences kept on purpose: a type-2 transaction with `maxFeePerGas = 0` is classified by the next rule; a type-1 transaction with an EMPTY access list is classified `legacy` (only a non-empty list makes it `eip2930`); a zero `maxPriorityFeePerGas` is stored as NULL; empty calldata is stored as NULL; a zero gas limit is decoded as 0 and refused by `validateTransaction` ("Invalid gas limit").
- viem's extra checks are mirrored: a typed transaction with chain id 0, or a tip above the fee cap, is a decode error (`-32000 Failed to decode transaction: ...`). The decode error texts themselves come from alloy and differ from viem's; only the prefix and code are the contract.
- The sender is recovered with `recover_signer_unchecked` (high-s signatures accepted), as viem's recovery does not enforce EIP-2 either; the node refuses such a transaction when it is forwarded.
- Deliberate divergence from viem: an EIP-4844 transaction keeps its `to` (viem's 4844 parser drops it, which looked like a viem bug rather than behaviour worth copying).
- Wei amounts are `U256` everywhere in Rust and decimal strings in the db; nonces are `u64` decoded and `i64` stored (SQLite INTEGER).
- Forwarding a held transaction uses id `requestId ?? 1` exactly as TypeScript (a request with `id: null` is forwarded, and answered, with id 1).
- When the upstream is unreachable while forwarding an accepted transaction (auto-forward), the transaction stays held (pending) and the answer is `-32603 Upstream unavailable: ...` with HTTP 502; TypeScript threw a generic 500 there.
- `eth_getTransactionCount` `pending`: when the node answers a JSON-RPC error, the request falls through to a plain forward (asked twice), as TypeScript did; when the node is unreachable the answer is the 502 above.
- A storage error during a JSON-RPC call answers `-32603 Internal error: ...` with HTTP 500 (TypeScript: Hono's generic 500 error object).
- `get_min_replacement_bump` reads the stored value as JavaScript `parseInt` does (`"12.5"` is 12), falling back to 10 when unparsable (TypeScript would throw on `BigInt(NaN)`).
- Unit tests run against an in-process fake node (`test_support::FakeNode`: chain 31337, accepts any raw transaction) instead of anvil; test transactions are signed in Rust with the TypeScript suite's key (`alloy-signer-local`, dev-dependency only). `hide_transaction` landed here (one statement) because the storage case "revives a discarded (hidden) transaction" is an intake case.
- Ported here: all 11 decoder cases, all 11 filter cases (including `checkNonceGap`, kept as a function although no production path calls it, as in TypeScript), the `getState` and `processTransaction` cases of `state.test.ts` (6), and the intake cases of `storage/mempool.test.ts` (add 5, get 1, by sender 2, update status 3, settings 7); plus 7 extra Rust cases for the viem semantics and the null-id/other-chain paths. The rest goes with the REST API task.
- Stage: the whole `api/rpc.test.ts` and the restart case "refuses a transaction signed for another chain" pass against the binary (28 cases in `test:rust-stage`). The other five restart cases call `/api/mempool/*` and wait for the next task.
