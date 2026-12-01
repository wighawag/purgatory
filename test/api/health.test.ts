import {describe, it, expect, beforeAll, afterEach} from 'vitest';
import {setupTestEnvironment} from '../fixtures/setup.js';
import {
	freePort,
	startPurgatory,
	type Purgatory,
} from '../harness/purgatory.js';

describe('Health and CORS', () => {
	let rpcUrl: string;
	let purgatory: Purgatory | undefined;

	beforeAll(async () => {
		rpcUrl = (await setupTestEnvironment()).rpcUrl;
	});

	afterEach(async () => {
		await purgatory?.stop();
		purgatory = undefined;
	});

	it('GET /health reports ok with a timestamp and a version', async () => {
		purgatory = await startPurgatory({rpcUrl});
		const res = await purgatory.request('/health');
		expect(res.status).toBe(200);
		const json = (await res.json()) as any;
		expect(json.status).toBe('ok');
		expect(new Date(json.timestamp).toISOString()).toBe(json.timestamp);
		expect(json.version).toMatch(/^\d+\.\d+\.\d+/);
	});

	it('GET /health/upstream reports the upstream chain id', async () => {
		purgatory = await startPurgatory({rpcUrl});
		const res = await purgatory.request('/health/upstream');
		expect(res.status).toBe(200);
		expect(await res.json()).toEqual({
			status: 'ok',
			chainId: '0x7a69',
			targetUrl: rpcUrl,
		});
	});

	it('GET /health/upstream is 503 when the upstream is unreachable', async () => {
		const deadUrl = `http://127.0.0.1:${await freePort()}`;
		purgatory = await startPurgatory({rpcUrl: deadUrl});
		const res = await purgatory.request('/health/upstream');
		expect(res.status).toBe(503);
		const json = (await res.json()) as any;
		expect(json.status).toBe('error');
		expect(typeof json.message).toBe('string');
	});

	it('answers CORS preflight requests', async () => {
		purgatory = await startPurgatory({rpcUrl});
		const res = await purgatory.request('/rpc', {
			method: 'OPTIONS',
			headers: {
				Origin: 'http://example.test',
				'Access-Control-Request-Method': 'POST',
			},
		});
		expect(res.status).toBe(204);
		expect(res.headers.get('access-control-allow-origin')).toBe(
			'http://example.test',
		);
		expect(res.headers.get('access-control-allow-credentials')).toBe('true');
		expect(res.headers.get('access-control-allow-methods')).toBe(
			'POST,GET,HEAD,OPTIONS,DELETE',
		);
		expect(res.headers.get('access-control-allow-headers')).toBe(
			'X-Custom-Header,Upgrade-Insecure-Requests,Content-Type,SIGNATURE',
		);
		expect(res.headers.get('access-control-max-age')).toBe('600');
	});

	it('adds CORS headers to responses', async () => {
		purgatory = await startPurgatory({rpcUrl});
		const res = await purgatory.request('/health', {
			headers: {Origin: 'http://example.test'},
		});
		expect(res.headers.get('access-control-allow-origin')).toBe(
			'http://example.test',
		);
		expect(res.headers.get('access-control-expose-headers')).toBe(
			'Content-Length,X-Kuma-Revision',
		);
	});
});
