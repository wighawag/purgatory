---
'purgatory-core': patch
'purgatory': patch
---

Key the db by chain identity. Purgatory reads the upstream's `eth_chainId` and block 0's hash (on start, before RPC requests and before forwarding held transactions; cached for 2 seconds and rechecked after any upstream error) and stores the pair in `MempoolState` under `chain_identity`. When the node serves another chain (another id, or a new genesis on the same id), the db is wiped exactly as `--reset-db` does and `chain identity changed (<old> to <new>): db reset` is logged. Always on, no flag; it follows a node replaced while purgatory runs. Transactions signed for another chain id than the node's are refused and never forwarded. New `POST /api/admin/check-chain-identity`, which the CLI calls on start.
