import {defineConfig} from 'vite';
import {sveltekit} from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';

// `vite dev` proxies the API to a running purgatory (PURGATORY_URL, default
// http://localhost:2000), so the dashboard can be developed with hot reload.
const PURGATORY_URL =
	(globalThis as any).process?.env?.PURGATORY_URL || 'http://localhost:2000';

export default defineConfig({
	plugins: [tailwindcss(), sveltekit()],
	build: {
		emptyOutDir: true,
		minify: true,
		sourcemap: false,
	},
	server: {
		proxy: {
			'/api': PURGATORY_URL,
			'/health': PURGATORY_URL,
		},
	},
});
