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

- [x] `dist plan` succeeds and lists the five targets plus the npm installer.
- [x] `dist build` for the local target produces an archive whose binary serves the dashboard at `/ui/` (built web included).
- [x] The generated workflows are committed; `dist plan` reports them up to date.
- [x] Nothing is published, tagged or pushed by this task.

## Blocked by

- `retire-typescript-implementation`

## Prompt

Goal: let a maintainer ship the Rust purgatory to npm and GitHub releases with a tag, keeping `npm i purgatory` / `npx purgatory` working for users. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. cargo-dist docs: https://opensource.axo.dev/cargo-dist/ (install `dist` with `cargo install cargo-dist --locked` or its installer script into a user-local bin dir; do not modify global system config).

Publishing, tagging and pushing are human steps and out of scope: never run a release, never push a tag.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): is the TypeScript implementation gone and does `pnpm verify` pass? If not, stop and report.

Keep commands bounded (cross-target builds are slow; only build the local target). RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.

## Decisions

- cargo-dist 0.34.0 (`dist`), installed from its GitHub release archive (checksum verified) into `~/.local/bin`; no global config touched. Config in `dist-workspace.toml` (written by `dist init`, then edited): GitHub hosting, the five targets, the npm installer (package `purgatory`, unscoped) with `publish-jobs = ["npm"]` (secret `NPM_TOKEN`).
- The dashboard is built on every build runner through `github-build-setup = "../build-setup.yml"` (`.github/build-setup.yml`: pnpm 11, Node 24, `pnpm install --frozen-lockfile --filter ./web...`, `pnpm web:build`), injected by `dist generate` before the cargo build. Those two commands were run in a fresh clone to check they work alone.
- `[profile.dist]` inherits `release` unchanged (full LTO, one codegen unit, stripped): `dist init` proposed `lto = "thin"`, which trades binary size for build time, the wrong way round for this tool.
- Crate version `0.1.0`, the next minor after the TypeScript `0.0.x` line on npm (the last one in this repo was `0.0.9`), so `npm i purgatory` moves users to the native package.
- `dist plan` lists the five archives plus `purgatory-npm-package.tar.gz` and passes (workflow up to date); `dist generate --check` passes. `dist build --artifacts=local --target x86_64-unknown-linux-gnu` produced `purgatory-x86_64-unknown-linux-gnu.tar.xz` (2.7 MB); its binary, extracted to a temp dir and started, served the dashboard at `/ui/` and reported version 0.1.0.
- CI (`.github/workflows/ci.yml`): Ubuntu 24.04, pnpm 11 and Node 24, the toolchain from `rust-toolchain.toml` through the runner's rustup, `Swatinem/rust-cache`, anvil from `foundry-rs/foundry-toolchain`, Playwright's Chromium (`--with-deps`) for the dashboard smoke test, then `pnpm verify`. It runs on branch pushes and pull requests (tags go to the release workflow).
- The release steps (NPM_TOKEN setup, bump, `dist plan`, tag, push) are in the README "Release" section. Nothing was published, tagged or pushed as a release.
- Follow-up (same day, asked by the human): npm publishing uses Trusted Publishing (OIDC) like the other wighawag packages, instead of an `NPM_TOKEN` secret. dist's built-in `npm` publish job only supports a token, so `publish-jobs = ["./publish-npm"]` calls a reusable workflow (`.github/workflows/publish-npm.yml`: Node 24, npm >= 11.5.1, no token), and `github-custom-job-permissions` grants that job `id-token: write`. dist 0.34 calls it with GitHub's self-repository syntax (`uses: $/.github/workflows/publish-npm.yml`, cargo-dist issue #2456). The trusted publisher to register on npmjs.com is `release.yml` (and `publish-npm.yml` as a second one if npm matches the called workflow).
- Follow-up (asked by the human after measuring): cargo-dist's npm installer kept a Node process (57.5 MB) running beside the binary (8 to 10 MB) for as long as purgatory ran, and a SIGTERM to that Node process left the binary orphaned. It is replaced by esbuild-style packages assembled from the release archives by `scripts/npm-packages.mjs`: one `purgatory-<os>-<cpu>` package per target (binary only, with `os`/`cpu`/`libc` so npm installs just one) and `purgatory`, whose `bin/purgatory.js` resolves that package and, on Linux and macOS, replaces itself with the binary through `process.execve` (Node >= 22.15 / 23.11): the running process IS purgatory (7.9 MB measured, no child, SIGTERM stops it). Windows and older Node fall back to a child process with signals forwarded. No postinstall script, so it also works where install scripts are blocked (pnpm's default). `installers = []` in dist; `publish-npm.yml` assembles with `--require-all` and publishes platform packages first, skipping versions already on npm. `npx purgatory` still keeps npm's own process (about 95 MB) as the parent; the README recommends installing for long-running use. `scripts/test-npm-packages.sh` (`pnpm test:npm`, part of `pnpm test`) checks the packaging end to end on Linux x86_64. New package names need a one-time placeholder publish (`scripts/npm-bootstrap.sh`, a human step) before a trusted publisher can be registered for them.
- Follow-up: npm refused the name `purgatory-win32-x64` ("Package name triggered spam detection") during the placeholder bootstrap; the other four placeholders were created. The Windows package is renamed `purgatory-windows-x64`. Package names now live only in `npm/platforms.json`: `scripts/npm-packages.mjs` writes the `<platform> <arch>` to package map into the main package (`bin/packages.json`), which the `purgatory` command reads. A platform can be left out of npm with `"npm": false` there (its users are told to take the binary from the GitHub release). Zip extraction falls back to Python's `zipfile` where `unzip` is missing.
- Follow-up (first release run, tag v0.1.0): the Windows build failed in the dashboard step (Vite 8 could not load `web/vite.config.ts` on the Windows runner: "Failed to resolve entry for package vite"); the other four targets built, nothing was released or published. Instead of debugging Node tooling on Windows, the dashboard is now built ONCE on Linux by a dist plan job (`plan-jobs = ["./build-web"]`, `.github/workflows/build-web.yml`, artifact `web-build`) and every build runner downloads it in `build-setup.yml` before cargo: identical dashboard bytes on every platform, no Node on build runners. The `v0.1.0` tag (which had produced no release) was moved to the fixed commit.
- Follow-up: the first native version is `0.1.1`, not `0.1.0`: an older, unrelated `purgatory` package published `1.0.0` and `0.1.0` in 2017 (since removed), and npm never accepts a version number twice. The `v0.1.0` run created the GitHub release and published the five platform packages at 0.1.0, then npm refused `purgatory@0.1.0`.
