# purgatory dashboard

The dashboard served by purgatory at `/ui`: a static SvelteKit app (adapter-static, SPA fallback `index.html`, `paths.base = '/ui'`) built into `web/build` and embedded in the Rust binary (`crates/purgatory/src/ui.rs`, `rust-embed`). It only talks to purgatory's REST API (`/api/mempool/*`, relative URLs).

Built from `template-svelte-shadcn` (shadcn-svelte, Tailwind). The conventions are in the repo's `AGENTS.md`.

## Develop

Either, with hot reload, against a running purgatory (the dev server proxies `/api` to it; `PURGATORY_URL` defaults to `http://localhost:2000`):

```sh
cargo run -- --rpc-url http://localhost:8545   # in one terminal
pnpm --filter ./web dev                          # in another, open the printed URL + /ui/
```

or rebuild on change and let a debug binary serve it (debug builds read `web/build` from disk, so a reload is enough):

```sh
pnpm --filter ./web build:watch
cargo run -- --rpc-url http://localhost:8545    # open http://localhost:2000/ui/
```

A release binary embeds `web/build` at compile time: run `pnpm --filter ./web build` before `cargo build --release`. Without a web build the binary still builds and `/ui/` says the dashboard was not built.

## Checks

`pnpm check`, `pnpm test`, `pnpm build`. The browser smoke test is in the acceptance suite (`test/ui/dashboard.test.ts`, headless Chromium through Playwright, Rust binary only).
