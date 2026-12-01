---
title: 'Svelte (shadcn) dashboard at /ui, embedded in the Rust binary'
slug: svelte-dashboard-embedded
spec: rust-rewrite
blockedBy: [rust-mempool-rest-api]
covers: [11, 12]
---

## What to build

A new dashboard as a static SvelteKit app in `web/`, built from `template-svelte-shadcn`, served by the Rust binary at `/ui` from embedded files.

- `web/`: copy the `web/` app of `~/dev/github/wighawag/template-svelte-shadcn` (also on GitHub as `wighawag/template-svelte-shadcn`) without its git history (purgatory's template parent is `template-agnostic-server`; grafting a second template history through a `stem` remote is not wanted). Keep shadcn-svelte, Tailwind, the template's conventions (logic-minimal `.svelte`, no `.svelte.ts`, only `src/lib/kit` imports `$app/*`) and their boundary tests; carry the relevant parts of the template's `AGENTS.md` into the repo's agent docs. Remove what an embedded localhost dashboard should not have: the service worker, PWA icon generation, the IPFS emulator `serve` script, unused template pages.
- SvelteKit `adapter-static` SPA: `paths.base = '/ui'`, fallback `index.html`; API calls use relative `/api/mempool/*` URLs.
- Features (parity with the htmx page in `packages/server/src/ui`): stats (pending, forwarded, dropped, unique senders, oldest pending age); settings (auto-forward toggle, minimum gas price in gwei, replacement toggle and bump %); transaction list with pending/history views, per-transaction include, drop and hide, nonce-conflict highlighting computed client-side from the pending list; hidden transactions with restore; flush all and clear pending (with confirmation). Polling: transactions every 2 s, stats and settings every 5 s. Errors from the API are shown (toast), not swallowed.
- Rust: `rust-embed` over `web/build` with `allow_missing` (so `cargo build` works before the web build; `/ui/` then serves a short "dashboard not built" page); `GET /ui` and `/ui/*` serve embedded files with correct content types and fall back to `index.html` for unknown paths under `/ui`; `GET /` redirects to `/ui/`. The old `/ui/partials/*`, `/ui/actions/*` and `/setup` routes do not exist in Rust.
- Dev loop documented: `vite dev` with a proxy for `/api` to a running purgatory, or `vite build --watch` + `cargo run`.

## Acceptance criteria

- [ ] `pnpm --filter ./web check`, `pnpm --filter ./web test`, `pnpm --filter ./web build` pass.
- [ ] An acceptance test starts the release binary (built after the web build) and asserts `/ui/` serves the app HTML, a hashed JS asset is served with a JavaScript content type, an unknown `/ui/some/path` returns the app HTML, and `GET /` redirects to `/ui/`.
- [ ] Every feature listed above works against the Rust binary in a browser (checked manually or with a Playwright smoke test; state which in the final report).
- [ ] The binary still builds with `web/build` absent.

## Blocked by

- `rust-mempool-rest-api`

## Prompt

Goal: replace the htmx dashboard with a Svelte one that ships inside the Rust binary. The why of the rewrite is ADR `docs/adr/0001-rust-binary-with-embedded-svelte-dashboard.md`; the user stories are in `work/specs/tasked/rust-rewrite.md`; the behaviour this task must deliver is stated in THIS file. The data contract is the REST API in `packages/server/src/api/mempool.ts` (now also served by the Rust binary); the current page to match feature-wise is `packages/server/src/ui/`.

Follow the template's architecture rules: business logic (API client, polling, conflict detection, gwei conversion) in plain `.ts` modules exposed as stores, components only render. Keep the bundle lean; the dashboard is a dev tool.

FIRST, check this task against current reality (launch snapshot, may have DRIFTED): does the Rust binary serve the full `/api/mempool` API, and does the template still have the structure described (adapter-static, `src/lib/kit` boundary)? If not, stop and report.

Keep commands bounded, stop any dev server or binary you start. RECORD non-obvious in-scope decisions in a `## Decisions` block at the end of your final report.
