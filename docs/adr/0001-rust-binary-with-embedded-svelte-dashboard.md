# Purgatory is a single Rust binary with an embedded static Svelte dashboard

Purgatory runs in every local dev stack, often several at once, and the Node.js version used about 108 MB RSS at idle and about 165 MB under load (330 MB in `tsx watch` dev mode), mostly runtime and dependency weight (`viem`, `@libsql/client`, `@hono/node-server`) rather than live data. We rewrote it in Rust (axum, rusqlite, alloy) to cut that to roughly a tenth, with a dashboard built as a static SvelteKit app (from `template-svelte-shadcn`) embedded in the binary, and we keep `npm i purgatory` working through a cargo-dist npm installer.

## Considered Options

- **Trim the Node.js version** (narrower `viem` imports, `--max-semi-space-size`, `node:sqlite`): estimated at 80 to 90 MB at best, still an order of magnitude above a native binary.
- **Server-rendered HTML + htmx in Rust** (maud/askama): workable, but the JSON API already covers everything the dashboard does, so a static SPA lets the server drop HTML templating entirely and reuses the existing Svelte templates.

## Consequences

- The Cloudflare Worker platform and the typed Hono client were dropped: both came from `template-agnostic-server` and were not used.
- The API-level tests run against a purgatory process over HTTP, which is what proved parity between the two implementations and now guards the Rust one.
