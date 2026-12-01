import {describe, it, expect, afterAll} from 'vitest';
import {parseEther, parseGwei, type Hex} from 'viem';
import {
	createSignedTransaction,
	createSignedEIP2930Transaction,
} from '../fixtures/tx.js';
import {TEST_ADDRESS, TEST_RECIPIENT} from '../fixtures/setup.js';
import {RPC_PORT} from '../fixtures/prool/url.js';
import {startPurgatory, type Purgatory} from '../harness/purgatory.js';

// Parity check: the same scripted session (seeded through JSON-RPC, then
// every REST route) against two implementations, each in front of its own
// fresh anvil; the JSON bodies are diffed with timestamps ignored.
//
// PARITY_A / PARITY_B: the two commands (default: the TypeScript CLI and
// target/release/purgatory).

const A = process.env.PARITY_A || 'node platforms/nodejs/dist/cli.js';
const B = process.env.PARITY_B || 'target/release/purgatory';

// Fields that legitimately differ between two runs.
const IGNORED = new Set([
	'createdAt',
	'forwardedAt',
	'droppedAt',
	'oldestPendingAge',
	'timestamp',
	'genesisHash',
	'version',
]);

// Known, explained differences: [step name, reason].
const EXPLAINED: Record<string, string> = {
	'admin tx/hidden with a hidden transaction':
		'TypeScript fails with 500 serializing bigint fields; Rust answers TransactionInfo shapes',
	'send invalid':
		'same code and prefix; the decode error text comes from viem vs alloy',
};

const SECOND_KEY =
	'0x5de4111afa1a4b94908f83103eb1f1706367c2e68ca870fc3fb9a804e5a6236a' as Hex;

type Step = {
	name: string;
	run: (p: Purgatory) => Promise<Response>;
};

function normalize(value: unknown): unknown {
	if (Array.isArray(value)) return value.map(normalize);
	if (value && typeof value === 'object') {
		const out: Record<string, unknown> = {};
		for (const [k, v] of Object.entries(value)) {
			if (IGNORED.has(k)) continue;
			// generic 500s (Hono onError): only their presence is compared, the
			// messages come from different parsers
			if (k === 'errors') {
				out[k] = '<errors>';
				continue;
			}
			out[k] = normalize(v);
		}
		return out;
	}
	return value;
}

const json = (body: unknown): RequestInit => ({
	method: 'POST',
	headers: {'Content-Type': 'application/json'},
	body: JSON.stringify(body),
});

function rpcStep(
	name: string,
	method: string,
	params: unknown[],
	id = 1,
): Step {
	return {
		name,
		run: (p) => p.request('/rpc', json({jsonrpc: '2.0', id, method, params})),
	};
}

const get = (name: string, path: string): Step => ({
	name,
	run: (p) => p.request(path),
});
const post = (name: string, path: string, body?: unknown): Step => ({
	name,
	run: (p) =>
		p.request(path, body === undefined ? {method: 'POST'} : json(body)),
});

async function script(): Promise<Step[]> {
	const chainId = 31337;
	const legacy = await createSignedTransaction({
		to: TEST_RECIPIENT,
		value: parseEther('0.001'),
		nonce: 0,
		gasPrice: parseGwei('10'),
		chainId,
	});
	const eip1559 = await createSignedTransaction({
		to: TEST_RECIPIENT,
		value: parseEther('0.002'),
		nonce: 1,
		maxFeePerGas: parseGwei('20'),
		maxPriorityFeePerGas: parseGwei('2'),
		chainId,
	});
	const eip2930 = await createSignedEIP2930Transaction({
		to: TEST_RECIPIENT,
		nonce: 2,
		gasPrice: parseGwei('15'),
		chainId,
		accessList: [
			{
				address: TEST_RECIPIENT,
				storageKeys: [
					'0x0000000000000000000000000000000000000000000000000000000000000001',
				],
			},
		],
	});
	const creation = await createSignedTransaction({
		nonce: 3,
		gasPrice: parseGwei('10'),
		gasLimit: 100000n,
		data: '0x6080604052602a60005534801561001557600080fd5b50',
		chainId,
	});
	const cheap = await createSignedTransaction({
		to: TEST_RECIPIENT,
		nonce: 4,
		gasPrice: parseGwei('0.5'),
		chainId,
	});
	const weakReplacement = await createSignedTransaction({
		to: TEST_RECIPIENT,
		value: 7n,
		nonce: 0,
		gasPrice: parseGwei('10.5'),
		chainId,
	});
	const replacement = await createSignedTransaction({
		to: TEST_RECIPIENT,
		value: 8n,
		nonce: 0,
		gasPrice: parseGwei('12'),
		chainId,
	});
	const otherChain = await createSignedTransaction({
		to: TEST_RECIPIENT,
		nonce: 5,
		chainId: 1,
	});
	const second = await createSignedTransaction({
		to: TEST_ADDRESS,
		nonce: 0,
		gasPrice: parseGwei('3'),
		chainId,
		privateKey: SECOND_KEY,
	});
	const second2 = await createSignedTransaction({
		to: TEST_ADDRESS,
		nonce: 1,
		gasPrice: parseGwei('3'),
		chainId,
		privateKey: SECOND_KEY,
	});
	const unknown = '0x' + 'ab'.repeat(32);
	// hashes are filled in as the script runs (same on both sides)
	const hashes: Record<string, string> = {};
	const send = (name: string, raw: Hex, key?: string): Step => ({
		name,
		run: async (p) => {
			const res = await p.request(
				'/rpc',
				json({
					jsonrpc: '2.0',
					id: 1,
					method: 'eth_sendRawTransaction',
					params: [raw],
				}),
			);
			const clone = res.clone();
			const body = (await clone.json()) as {result?: string};
			if (key && body.result) hashes[key] = body.result;
			return res;
		},
	});
	const h = (key: string) => hashes[key] ?? unknown;

	return [
		get('initial state', '/api/mempool/state'),
		get('initial stats', '/api/mempool/stats'),
		get('initial pending', '/api/mempool/pending'),
		get('initial history', '/api/mempool/history'),
		get('initial hidden', '/api/mempool/hidden'),
		post('auto-forward off', '/api/mempool/auto-forward', {enabled: false}),
		post('auto-forward invalid', '/api/mempool/auto-forward', {enabled: 'x'}),
		post('gas price decimal', '/api/mempool/gas-price', {
			minGasPrice: '1000000000',
		}),
		post('gas price hex', '/api/mempool/gas-price', {
			minGasPrice: '0x3b9aca00',
		}),
		post('gas price invalid', '/api/mempool/gas-price', {
			minGasPrice: 'invalid',
		}),
		post('replacement on', '/api/mempool/replacement-mode', {enabled: true}),
		post('replacement invalid', '/api/mempool/replacement-mode', {}),
		post('bump 15', '/api/mempool/replacement-bump', {percent: 15}),
		post('bump out of range', '/api/mempool/replacement-bump', {percent: 2000}),
		get('state after settings', '/api/mempool/state'),
		send('send legacy', legacy, 'legacy'),
		send('send eip1559', eip1559, 'eip1559'),
		send('send eip2930', eip2930, 'eip2930'),
		send('send contract creation', creation, 'creation'),
		send('send below minimum gas price', cheap),
		send('send weak replacement', weakReplacement),
		send('send replacement', replacement, 'replacement'),
		send('send other chain', otherChain),
		send('send second sender', second, 'second'),
		send('send second sender nonce 1', second2, 'second2'),
		send('send invalid', '0xinvalid' as Hex),
		rpcStep('send missing params', 'eth_sendRawTransaction', []),
		{
			name: 'getTransactionByHash legacy (replaced: forwarded to node)',
			run: (p) =>
				p.request(
					'/rpc',
					json({
						jsonrpc: '2.0',
						id: 2,
						method: 'eth_getTransactionByHash',
						params: [h('legacy')],
					}),
				),
		},
		...(['eip1559', 'eip2930', 'creation', 'replacement'] as const).map(
			(k): Step => ({
				name: `getTransactionByHash ${k}`,
				run: (p) =>
					p.request(
						'/rpc',
						json({
							jsonrpc: '2.0',
							id: 3,
							method: 'eth_getTransactionByHash',
							params: [h(k)],
						}),
					),
			}),
		),
		rpcStep('getTransactionCount pending', 'eth_getTransactionCount', [
			TEST_ADDRESS,
			'pending',
		]),
		rpcStep('getTransactionCount latest', 'eth_getTransactionCount', [
			TEST_ADDRESS,
			'latest',
		]),
		rpcStep('chainId', 'eth_chainId', []),
		get('pending', '/api/mempool/pending'),
		get('pending from', `/api/mempool/pending?from=${TEST_ADDRESS}`),
		get('pending page', '/api/mempool/pending?limit=2&offset=1'),
		get('pending offset only', '/api/mempool/pending?offset=2'),
		get('history', '/api/mempool/history'),
		get('history replaced', '/api/mempool/history?status=replaced'),
		get('history limit', '/api/mempool/history?limit=2'),
		{
			name: 'tx eip1559',
			run: (p) => p.request(`/api/mempool/tx/${h('eip1559')}`),
		},
		get('tx unknown', `/api/mempool/tx/${unknown}`),
		get('sender', `/api/mempool/sender/${TEST_ADDRESS}`),
		get('stats with transactions', '/api/mempool/stats'),
		{
			name: 'hide creation',
			run: (p) =>
				p.request(`/api/mempool/hide/${h('creation')}`, {method: 'POST'}),
		},
		{
			name: 'hide creation again',
			run: (p) =>
				p.request(`/api/mempool/hide/${h('creation')}`, {method: 'POST'}),
		},
		post('hide unknown', `/api/mempool/hide/${unknown}`),
		get('hidden', '/api/mempool/hidden'),
		get('hidden by address', `/api/mempool/hidden?address=${TEST_ADDRESS}`),
		get('admin tx/hidden with a hidden transaction', '/api/admin/tx/hidden'),
		{
			name: 'restore creation',
			run: (p) =>
				p.request(`/api/mempool/restore/${h('creation')}`, {method: 'POST'}),
		},
		{
			name: 'restore creation again',
			run: (p) =>
				p.request(`/api/mempool/restore/${h('creation')}`, {method: 'POST'}),
		},
		{
			name: 'admin hide',
			run: (p) => p.request('/api/admin/tx/hide', json({hash: h('creation')})),
		},
		post('admin hide missing hash', '/api/admin/tx/hide', {}),
		{
			name: 'admin restore',
			run: (p) =>
				p.request('/api/admin/tx/restore', json({hash: h('creation')})),
		},
		{
			name: 'drop eip2930 with reason',
			run: (p) =>
				p.request(
					`/api/mempool/drop/${h('eip2930')}`,
					json({reason: 'Test drop'}),
				),
		},
		{
			name: 'drop eip2930 again',
			run: (p) =>
				p.request(`/api/mempool/drop/${h('eip2930')}`, {method: 'POST'}),
		},
		post('drop unknown', `/api/mempool/drop/${unknown}`),
		{
			name: 'drop-batch',
			run: (p) =>
				p.request(
					'/api/mempool/drop-batch',
					json({hashes: [h('second2'), unknown]}),
				),
		},
		{
			name: 'include replacement',
			run: (p) =>
				p.request(`/api/mempool/include/${h('replacement')}`, {method: 'POST'}),
		},
		{
			name: 'include replacement again',
			run: (p) =>
				p.request(`/api/mempool/include/${h('replacement')}`, {method: 'POST'}),
		},
		post('include unknown', `/api/mempool/include/${unknown}`),
		{
			name: 'include-batch',
			run: (p) =>
				p.request(
					'/api/mempool/include-batch',
					json({hashes: [h('eip1559'), unknown]}),
				),
		},
		post('flush', '/api/mempool/flush'),
		get('history after flush', '/api/mempool/history'),
		get('stats after flush', '/api/mempool/stats'),
		send('send another', second2, 'second2b'),
		{
			name: 'clear',
			run: (p) => p.request('/api/mempool/clear', {method: 'DELETE'}),
		},
		get('pending after clear', '/api/mempool/pending'),
		{
			name: 'invalid JSON body',
			run: (p) =>
				p.request('/api/mempool/gas-price', {
					method: 'POST',
					headers: {'Content-Type': 'application/json'},
					body: 'nope',
				}),
		},
		get('unknown route', '/api/mempool/nope'),
		get('wrong method', '/api/mempool/flush'),
		post('wrong method on GET route', '/api/mempool/stats'),
		post('admin setup-db', '/api/admin/setup-db'),
		post('admin check-chain-identity', '/api/admin/check-chain-identity'),
		post('admin reset-db', '/api/admin/reset-db'),
		get('state after reset', '/api/mempool/state'),
		get('history after reset', '/api/mempool/history'),
	];
}

type Result = {status: number; body: unknown};

async function runScript(cmd: string, poolId: number): Promise<Result[]> {
	const previous = process.env.PURGATORY_CMD;
	process.env.PURGATORY_CMD = cmd;
	const p = await startPurgatory({
		rpcUrl: `http://localhost:${RPC_PORT}/${poolId}`,
		env: {DEV: 'true'},
	});
	process.env.PURGATORY_CMD = previous;
	try {
		const results: Result[] = [];
		for (const step of await script()) {
			const res = await step.run(p);
			const text = await res.text();
			let body: unknown = text;
			try {
				body = JSON.parse(text);
			} catch {
				// not JSON
			}
			results.push({status: res.status, body: normalize(body)});
		}
		return results;
	} finally {
		await p.stop();
	}
}

describe('parity between two implementations', () => {
	const unexplained: string[] = [];
	afterAll(() => {
		if (unexplained.length) console.log(unexplained.join('\n'));
	});

	it('answers every route the same way', async () => {
		const pool = 9000 + (process.pid % 500) * 2;
		const [a, b] = [await runScript(A, pool), await runScript(B, pool + 1)];
		const steps = await script();
		const report: string[] = [];
		for (let i = 0; i < steps.length; i++) {
			const same =
				a[i].status === b[i].status &&
				JSON.stringify(a[i].body) === JSON.stringify(b[i].body);
			if (same) continue;
			const name = steps[i].name;
			const line = `${name}: A ${a[i].status} ${JSON.stringify(a[i].body)}\n   B ${b[i].status} ${JSON.stringify(b[i].body)}`;
			if (EXPLAINED[name]) {
				report.push(`explained (${EXPLAINED[name]}) ${line}`);
			} else {
				unexplained.push(`UNEXPLAINED ${line}`);
			}
		}
		console.log(
			`${steps.length} steps compared, ${report.length} explained differences:\n${report.join('\n')}`,
		);
		expect(unexplained).toEqual([]);
	}, 120_000);
});
