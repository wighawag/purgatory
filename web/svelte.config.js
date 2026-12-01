import adapter from '@sveltejs/adapter-static';
import {vitePreprocess} from '@sveltejs/vite-plugin-svelte';

/**
 * The dashboard is a static single-page app embedded in the purgatory binary
 * and served at `/ui` (see crates/purgatory/src/ui.rs): every unknown path
 * under `/ui` gets `index.html`, which is the SPA fallback below.
 *
 * @type {import('@sveltejs/kit').Config}
 */
const config = {
	preprocess: vitePreprocess(),

	kit: {
		adapter: adapter({
			assets: 'build',
			pages: 'build',
			fallback: 'index.html',
		}),
		paths: {
			base: '/ui',
			// absolute asset paths: the fallback page is served at any depth
			// under /ui, where relative ones would point to the wrong place
			relative: false,
		},
		alias: {
			// WHICH UI KIT PAINTS THE BUILDING BLOCKS: only `src/lib/core/ui/*`
			// imports through this (see src/lib/core/ui/README.md).
			$ui: 'src/lib/shadcn/ui',
		},
	},
};

export default config;
