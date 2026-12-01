# purgatory-core

## 0.0.8

### Patch Changes

- 7f57ecc: Key the db by chain identity. Purgatory reads the upstream's `eth_chainId` and block 0's hash (before RPC requests and before forwarding held transactions, and on start in the nodejs CLI; cached for 2 seconds and rechecked after any upstream error; uncached before forwarding held transactions) and stores the pair in `MempoolState` under `chain_identity`. When the node serves another chain (another id, or a new genesis on the same id), the db is wiped exactly as `--reset-db` does (held transactions, history and mempool settings) and `chain identity changed (<old> to <new>): db reset` is logged. Always on, no flag; it follows a node replaced while purgatory runs. A db with no stored identity adopts the node's. Transactions signed for another chain id than the node's are refused and never forwarded. When the identity cannot be read, accepting and forwarding transactions fail with `Upstream unavailable` (HTTP 502) while other requests pass through. New `POST /api/admin/check-chain-identity`, which the CLI calls on start.

## 0.0.7

### Patch Changes

- 05846ea: Fix UNIQUE constraint crash when resubmitting a previously discarded transaction. `addTransaction` now uses `ON CONFLICT(hash) DO UPDATE`, so a client resubmitting the same raw transaction revives the existing row back to `pending` (clearing `deleted_at`, `dropped_at`, `drop_reason`, `forwarded_at` and refreshing `created_at`) instead of throwing `SQLITE_CONSTRAINT_PRIMARYKEY`.

## 0.0.6

### Patch Changes

- latest deps

## 0.0.5

### Patch Changes

- 8d6b3ce: memory leak prevention

## 0.0.4

### Patch Changes

- hidden tx

## 0.0.3

### Patch Changes

- fix nonce when gap

## 0.0.2

### Patch Changes

- new style

## 0.0.1

### Patch Changes

- first release
