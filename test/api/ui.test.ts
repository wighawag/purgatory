import {describe, it, expect, beforeAll, afterAll} from 'vitest';
import {setupTestEnvironment} from '../fixtures/setup.js';
import {
	DEFAULT_PURGATORY_CMD,
	startPurgatory,
	type Purgatory,
} from '../harness/purgatory.js';

// The embedded dashboard (Rust binary built after `pnpm --filter ./web
// build`). The TypeScript CLI served another dashboard (htmx), so these
// cases only run against another implementation.
const isTypeScriptCli =
	(process.env.PURGATORY_CMD || DEFAULT_PURGATORY_CMD) ===
	DEFAULT_PURGATORY_CMD;

describe.skipIf(isTypeScriptCli)('Dashboard at /ui', () => {
	let purgatory: Purgatory;

	beforeAll(async () => {
		const {rpcUrl} = await setupTestEnvironment();
		purgatory = await startPurgatory({rpcUrl});
	});

	afterAll(async () => {
		await purgatory?.stop();
	});

	async function appHtml(path: string): Promise<string> {
		const res = await purgatory.request(path);
		expect(res.status).toBe(200);
		expect(res.headers.get('content-type')).toMatch(/^text\/html/);
		return res.text();
	}

	it('serves the app HTML at /ui/', async () => {
		const html = await appHtml('/ui/');
		expect(html).toContain('/ui/_app/immutable/');
	});

	it('serves a hashed JS asset with a JavaScript content type', async () => {
		const html = await appHtml('/ui/');
		const asset = /\/ui\/_app\/immutable\/[^"]+\.js/.exec(html)?.[0];
		expect(asset).toBeDefined();
		const res = await purgatory.request(asset!);
		expect(res.status).toBe(200);
		expect(res.headers.get('content-type')).toMatch(/javascript/);
		expect((await res.text()).length).toBeGreaterThan(0);
	});

	it('answers an unknown path under /ui with the app HTML', async () => {
		const html = await appHtml('/ui/some/path');
		expect(html).toContain('/ui/_app/immutable/');
	});

	it('redirects GET / to /ui/', async () => {
		const res = await purgatory.request('/', {redirect: 'manual'});
		expect([301, 302, 303, 307, 308]).toContain(res.status);
		expect(res.headers.get('location')).toBe('/ui/');
	});

	it('still serves JSON-RPC on POST /', async () => {
		const json = await purgatory.rpc('eth_chainId');
		expect(json.result).toBe('0x7a69');
	});
});
