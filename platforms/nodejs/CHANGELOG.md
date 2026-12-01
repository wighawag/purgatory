# purgatory

## 0.0.9

### Patch Changes

- 7f57ecc: Key the db by chain identity. Purgatory reads the upstream's `eth_chainId` and block 0's hash (before RPC requests and before forwarding held transactions, and on start in the nodejs CLI; cached for 2 seconds and rechecked after any upstream error; uncached before forwarding held transactions) and stores the pair in `MempoolState` under `chain_identity`. When the node serves another chain (another id, or a new genesis on the same id), the db is wiped exactly as `--reset-db` does (held transactions, history and mempool settings) and `chain identity changed (<old> to <new>): db reset` is logged. Always on, no flag; it follows a node replaced while purgatory runs. A db with no stored identity adopts the node's. Transactions signed for another chain id than the node's are refused and never forwarded. When the identity cannot be read, accepting and forwarding transactions fail with `Upstream unavailable` (HTTP 502) while other requests pass through. New `POST /api/admin/check-chain-identity`, which the CLI calls on start.
- Updated dependencies [7f57ecc]
  - purgatory-core@0.0.8

## 0.0.8

### Patch Changes

- 1e93743: Bump `@hono/node-server` from `^1.13.8` to `^2.0.12`, clearing GHSA-frvp-7c67-39w9, which has no fix on the 1.x line.

  This is a runtime dependency of the published `purgatory` binary, so consumers pick up the new major on install. The only API used here is `serve({fetch, port})`, which is unchanged in 2.x; the server was started and verified to answer requests. Note that `@hono/node-server` 2.x requires **Node >= 20**.

- Updated dependencies [05846ea]
  - purgatory-core@0.0.7

## 0.0.7

### Patch Changes

- latest deps
- Updated dependencies
  - purgatory-core@0.0.6

## 0.0.6

### Patch Changes

- Updated dependencies [8d6b3ce]
  - purgatory-core@0.0.5

## 0.0.5

### Patch Changes

- Updated dependencies
  - purgatory-core@0.0.4

## 0.0.4

### Patch Changes

- Updated dependencies
  - purgatory-core@0.0.3

## 0.0.3

### Patch Changes

- new style
- Updated dependencies
  - purgatory-core@0.0.2

## 0.0.2

### Patch Changes

- readme

## 0.0.1

### Patch Changes

- first release
- Updated dependencies
  - purgatory-core@0.0.1
