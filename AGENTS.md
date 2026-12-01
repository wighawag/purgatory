# purgatory: notes for agents

purgatory is one Rust binary (`crates/purgatory`) with a static SvelteKit dashboard (`web/`) embedded in it, served at `/ui`. `test/` is the out-of-process acceptance suite that drives a purgatory process over HTTP. The why is in `docs/adr/`; the planned work in `work/` (protocol in `work/protocol/`).

## Checks

- Rust: `cargo test`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`.
- Web (in `web/`): `pnpm check`, `pnpm test`, `pnpm build`.
- Acceptance: `pnpm test:acceptance:rust` (builds the web app, then the release binary, then runs `test/`). See `test/README.md`.

## Web: Svelte conventions (from template-svelte-shadcn)

- **`.svelte` files must be logic-less or logic-minimal.** They only render UI and wire props/stores together. Small presentational conveniences are fine (a display formatter, a class toggle, local open/closed state). Business logic, API calls, polling, data derivation (nonce conflicts, gwei conversion) and error handling live in plain `.ts` modules (`web/src/lib/purgatory/*`) that components import.
- **Never create `.svelte.ts` files.** No runes (`$state`, `$derived`, `$effect`, ...) outside `.svelte` components. Reactivity crosses the boundary as Svelte stores (`writable`/`readable`/`derived`); prefer factories returning `{subscribe, ...actions}`.
- **Only `web/src/lib/kit` may import `$app/*`.** `web/src/lib/core` takes what it needs from the framework as parameters; `web/src/routes/**` is exempt. `web/src/lib/index.ts` is the composition root.
- **`core/` reaches the UI kit only through `$ui`** (aliased to `web/src/lib/shadcn/ui`), never `$lib/shadcn` directly. App code (`src/routes`, `src/lib/ui`) uses shadcn directly.

These are enforced by `web/test/svelte-conventions-boundary.test.ts`, `web/test/framework-boundary.test.ts` and `web/test/ui-kit-boundary.test.ts` (the logic-minimal rule is left to review).

## Machine discipline

Keep commands bounded (`timeout`), stop every process you start (purgatory, anvil, vite) by process group, and keep test databases in temp dirs, never in the repo.
