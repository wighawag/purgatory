---
title: 'Distribution: cargo-dist release workflow + npm installer package, and CI running verify'
slug: cargo-dist-npm-distribution
spec: rust-rewrite
blockedBy: [retire-typescript-implementation]
covers: [3, 16]
---

## What to build

Release plumbing so that publishing is a tag away, without publishing anything.

- cargo-dist (`dist`) configuration (`dist-workspace.toml` or the `Cargo.toml` metadata `dist init` writes): GitHub releases plus an npm installer package named `purgatory`; targets `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc`. The generated release workflow builds `web/` (pnpm) before the cargo build on every target, so the embedded dashboard is present in release binaries.
- The crate version continues the npm line (next version above the published `0.0.8`, e.g. `0.1.0`), so `npm i purgatory` upgrades users from the TypeScript package to the native one.
- A CI workflow (`.github/workflows/ci.yml`) running `pnpm install` then `pnpm verify` on pushes and pull requests (Linux), with Node + pnpm set up, the Rust toolchain from `rust-toolchain.toml`, and `anvil` installed (foundry toolchain action) for the acceptance suite.
- README "Release" section: the exact steps a human runs to publish (bump version, tag, push; required secrets such as `NPM_TOKEN`).

## Acceptance criteria

- [ ] `dist plan` succeeds and lists the five targets plus the npm installer.
- [ ] `dist build` for the local target produces an archive whose binary serves the dashboard at `/ui/` (built web included).
- [ ] The generated workflows are committed; `dist plan` reports them up to date.
- [ ] Nothing is published, tagged or pushed by this task.

## Blocked by

- `retire-typescript-implementation`

## Prompt

Goal: let a maintainer ship the Rust purgatory to npm and GitHub releases with a tag, keeping `npm i purgatory` / `npx purgatory` working for users. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. cargo-dist docs: https://opensource.axo.dev/cargo-dist/ (install `dist` with `cargo install cargo-dist --locked` or its installer script into a user-local bin dir; do not modify global system config).

Publishing, tagging and pushing are human steps and out of scope: never run a release, never push a tag.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): is the TypeScript implementation gone and does `pnpm verify` pass? If not, stop and report.

Keep commands bounded (cross-target builds are slow; only build the local target). RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.
