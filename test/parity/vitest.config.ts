import {join} from 'node:path';
import {defineConfig} from 'vitest/config';

// The parity check (not part of the acceptance suite): see parity.test.ts.
export default defineConfig({
	test: {
		root: join(import.meta.dirname, '..'),
		include: ['parity/**/*.test.ts'],
		environment: 'node',
		testTimeout: 120_000,
		globalSetup: [
			join(import.meta.dirname, '../harness/no-leftovers.ts'),
			join(import.meta.dirname, '../fixtures/prool/globalSetup.ts'),
		],
	},
});
