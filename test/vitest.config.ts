import {join} from 'node:path';
import {defineConfig} from 'vitest/config';

export default defineConfig({
	test: {
		include: ['**/*.test.ts'],
		exclude: ['node_modules/**', 'parity/**'],
		environment: 'node',
		// each case starts its own purgatory process
		testTimeout: 30_000,
		hookTimeout: 30_000,
		globalSetup: [
			join(import.meta.dirname, './harness/no-db-in-repo.ts'),
			join(import.meta.dirname, './harness/no-leftovers.ts'),
			join(import.meta.dirname, './fixtures/prool/globalSetup.ts'),
		],
	},
});
