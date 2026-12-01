import {describe, it, expect, beforeEach, afterEach} from 'vitest';
import {mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {privateKeyToAccount} from 'viem/accounts';
import {createSignedTransaction} from '../fixtures/tx.js';
import {TEST_PRIVATE_KEY, TEST_RECIPIENT} from '../fixtures/setup.js';
import {NODE_URL, ReplaceableNode, type NodeOptions} from '../fixtures/node.js';
import {startPurgatory, type Purgatory} from '../harness/purgatory.js';
import {CHAIN_IDENTITY_KEY} from '../harness/storage.js';

// A purgatory running in front of a node that is restarted or replaced
// behind it, on a persistent (file) db.

const SENDER = privateKeyToAccount(TEST_PRIVATE_KEY).address;
const GENESIS_TIME = 1_700_000_000;

// The "db reset" lines the process printed (the in-process suite captured
// them through the guard's `log` option).
function resetLogs(p: Purgatory): string[] {
	return p.output.filter((line) => /^chain identity changed \(/.test(line));
}

describe('purgatory keyed by chain identity, node restarted behind it', () => {
	let dir: string;
	let node: ReplaceableNode;
	let running: Purgatory[];

	async function start(recheckIntervalMs: number): Promise<Purgatory> {
		const p = await startPurgatory({
			rpcUrl: NODE_URL,
			db: join(dir, 'purgatory.db'),
			args: ['--chain-recheck-interval-ms', String(recheckIntervalMs)],
			env: {DEV: 'true'},
		});
		running.push(p);
		return p;
	}

	async function rpc<T = unknown>(
		p: Purgatory,
		method: string,
		params: unknown[] = [],
	): Promise<{result?: T; error?: {message: string}}> {
		return p.rpc<T>(method, params);
	}

	async function send(p: Purgatory, nonce: number, chainId = 31337) {
		const raw = await createSignedTransaction({
			to: TEST_RECIPIENT,
			value: 1n,
			nonce,
			chainId,
		});
		return rpc<string>(p, 'eth_sendRawTransaction', [raw]);
	}

	async function setAutoForward(p: Purgatory, enabled: boolean) {
		await p.request('/api/mempool/auto-forward', {
			method: 'POST',
			headers: {'Content-Type': 'application/json'},
			body: JSON.stringify({enabled}),
		});
	}

	// one transaction forwarded (history), one held
	async function forwardedAndHeld(p: Purgatory) {
		const forwarded = await send(p, 0);
		expect(forwarded.error).toBeUndefined();
		await setAutoForward(p, false);
		const held = await send(p, 1);
		expect(held.error).toBeUndefined();
		const history = await p.storage.getTransactionHistory();
		expect(history.map((t) => t.status).sort()).toEqual([
			'forwarded',
			'pending',
		]);
		return {forwardedHash: forwarded.result!, heldHash: held.result!};
	}

	async function replaceNode(options: NodeOptions) {
		await node.stop();
		await node.start(options);
	}

	async function nodeNonce(): Promise<number> {
		return Number(
			await node.rpc<string>('eth_getTransactionCount', [SENDER, 'latest']),
		);
	}

	beforeEach(() => {
		dir = mkdtempSync(join(tmpdir(), 'purgatory-identity-'));
		node = new ReplaceableNode();
		running = [];
	});

	afterEach(async () => {
		for (const p of running) await p.stop();
		await node.stop();
		rmSync(dir, {recursive: true, force: true});
	});

	// The guard alone (no transaction intake): rows seeded in the db.

	it('checks the chain identity on start and stores it', async () => {
		await node.start({timestamp: GENESIS_TIME});
		const p = await start(100);
		const stored = await p.storage.getState(CHAIN_IDENTITY_KEY);
		expect(stored).toMatch(/^31337:0x[0-9a-f]{64}$/);
		expect(p.output).toContain(`chain identity: ${stored}`);

		const res = await p.request('/api/admin/check-chain-identity', {
			method: 'POST',
		});
		expect(res.status).toBe(200);
		expect(await res.json()).toEqual({
			success: true,
			identity: {chainId: 31337, genesisHash: stored!.split(':')[1]},
			reset: false,
		});
	});

	it('starts without a reachable node and checks on the first request', async () => {
		const p = await start(100);
		expect(
			p.output.some((l) => l.startsWith('chain identity not checked yet (')),
		).toBe(true);
		const down = await p.request('/api/admin/check-chain-identity', {
			method: 'POST',
		});
		expect(down.status).toBe(502);
		expect(((await down.json()) as any).success).toBe(false);

		await node.start({timestamp: GENESIS_TIME});
		await new Promise((r) => setTimeout(r, 150));
		expect((await rpc(p, 'eth_blockNumber')).error).toBeUndefined();
		expect(await p.storage.getState(CHAIN_IDENTITY_KEY)).toMatch(/^31337:0x/);
	});

	it('wipes seeded rows when a request finds a new genesis behind it', async () => {
		await node.start({timestamp: GENESIS_TIME});
		const p = await start(100);
		const before = await p.storage.getState(CHAIN_IDENTITY_KEY);
		await p.storage.insertTransaction({
			hash: '0x01',
			from: SENDER,
			nonce: 0,
			chainId: 31337,
		});
		await p.storage.setAutoForward(false);

		await replaceNode({timestamp: GENESIS_TIME + 1});
		await new Promise((r) => setTimeout(r, 150));
		expect((await rpc(p, 'eth_blockNumber')).error).toBeUndefined();

		const after = await p.storage.getState(CHAIN_IDENTITY_KEY);
		expect(after).not.toBe(before);
		expect(resetLogs(p)).toEqual([
			`chain identity changed (${before} to ${after}): db reset`,
		]);
		expect(
			await p.storage.getTransactionHistory({includeHidden: true}),
		).toEqual([]);
		expect(await p.storage.isAutoForward()).toBe(true);
	});

	it('reports a reset from check-chain-identity after a restart with a new chain id', async () => {
		await node.start({timestamp: GENESIS_TIME});
		// a long interval: only the fresh check sees the new node
		const p = await start(60_000);
		await p.storage.insertTransaction({hash: '0x01', from: SENDER, nonce: 0});
		await replaceNode({timestamp: GENESIS_TIME, chainId: 31338});

		const res = await p.request('/api/admin/check-chain-identity', {
			method: 'POST',
		});
		const json = (await res.json()) as any;
		expect(json.success).toBe(true);
		expect(json.identity.chainId).toBe(31338);
		expect(json.reset).toBe(true);
		expect(await p.storage.getTransactionHistory()).toEqual([]);
		expect(resetLogs(p)).toHaveLength(1);
	});

	// With transaction intake.

	it('keeps held transactions and history across a node restart with the same identity', async () => {
		const persistent = {
			timestamp: GENESIS_TIME,
			stateFile: join(dir, 'anvil-state.json'),
		};
		await node.start(persistent);
		const p = await start(100);
		const {forwardedHash, heldHash} = await forwardedAndHeld(p);
		const identity = await p.storage.getState(CHAIN_IDENTITY_KEY);
		expect(identity).toMatch(/^31337:0x[0-9a-f]{64}$/);

		await replaceNode(persistent);
		await new Promise((r) => setTimeout(r, 150));
		expect((await rpc(p, 'eth_blockNumber')).error).toBeUndefined();

		expect(resetLogs(p)).toEqual([]);
		expect(await p.storage.getState(CHAIN_IDENTITY_KEY)).toBe(identity);
		expect((await p.storage.getTransaction(forwardedHash))?.status).toBe(
			'forwarded',
		);
		expect((await p.storage.getTransaction(heldHash))?.status).toBe('pending');

		// and across a purgatory restart on the same db
		await p.stop();
		const again = await start(100);
		expect((await rpc(again, 'eth_blockNumber')).error).toBeUndefined();
		expect(resetLogs(again)).toEqual([]);
		expect(await again.storage.getTransactionHistory()).toHaveLength(2);

		// the held transaction is still valid on this chain
		const flushed = await again.request('/api/mempool/flush', {
			method: 'POST',
		});
		expect(((await flushed.json()) as any).data).toEqual({
			forwarded: 1,
			failed: 0,
		});
		expect(await nodeNonce()).toBe(2);
	});

	for (const [name, next] of [
		['a new genesis on the same id', {timestamp: GENESIS_TIME + 1}],
		['a new chain id', {timestamp: GENESIS_TIME, chainId: 31338}],
	] as const) {
		it(`wipes held transactions and history after a restart with ${name}`, async () => {
			await node.start({timestamp: GENESIS_TIME});
			const p = await start(100);
			await forwardedAndHeld(p);
			const before = await p.storage.getState(CHAIN_IDENTITY_KEY);

			await replaceNode(next);
			await new Promise((r) => setTimeout(r, 150));
			expect((await rpc(p, 'eth_blockNumber')).error).toBeUndefined();

			const after = await p.storage.getState(CHAIN_IDENTITY_KEY);
			expect(after).not.toBe(before);
			expect(after).toMatch(new RegExp(`^${next.chainId ?? 31337}:0x`));
			expect(resetLogs(p)).toEqual([
				`chain identity changed (${before} to ${after}): db reset`,
			]);
			// as after --reset-db: no rows, settings back to their defaults
			expect(
				await p.storage.getTransactionHistory({includeHidden: true}),
			).toEqual([]);
			expect(await p.storage.isAutoForward()).toBe(true);
			expect(await nodeNonce()).toBe(0);
		});
	}

	it('forwards nothing to a replaced node, even within the recheck interval', async () => {
		await node.start({timestamp: GENESIS_TIME});
		// a long interval: only the forced check before forwarding can see it
		const p = await start(60_000);
		await setAutoForward(p, false);
		const held = await send(p, 0);
		expect(held.error).toBeUndefined();

		// same id, new genesis, no request in between
		await replaceNode({timestamp: GENESIS_TIME + 1});

		const include = await p.request(`/api/mempool/include/${held.result}`, {
			method: 'POST',
		});
		expect(include.status).toBe(400);
		expect(((await include.json()) as any).error).toMatch(/not found/);

		const flush = await p.request('/api/mempool/flush', {method: 'POST'});
		expect(((await flush.json()) as any).data).toEqual({
			forwarded: 0,
			failed: 0,
		});

		expect(await nodeNonce()).toBe(0);
		expect(resetLogs(p)).toHaveLength(1);
	});

	it('keeps held transactions and forwards nothing while the node is down', async () => {
		await node.start({timestamp: GENESIS_TIME});
		const p = await start(100);
		await setAutoForward(p, false);
		const held = await send(p, 0);
		expect(held.error).toBeUndefined();
		await node.stop();

		const include = await p.request(`/api/mempool/include/${held.result}`, {
			method: 'POST',
		});
		expect(include.status).toBe(502);
		expect(((await include.json()) as any).error).toMatch(
			/^Upstream unavailable/,
		);

		const batch = await p.request('/api/mempool/include-batch', {
			method: 'POST',
			headers: {'Content-Type': 'application/json'},
			body: JSON.stringify({hashes: [held.result]}),
		});
		expect(batch.status).toBe(502);

		const flush = await p.request('/api/mempool/flush', {method: 'POST'});
		expect(((await flush.json()) as any).data).toEqual({
			forwarded: 0,
			failed: 1,
		});

		expect((await p.storage.getTransaction(held.result as any))?.status).toBe(
			'pending',
		);
		expect(resetLogs(p)).toEqual([]);
	});

	it('refuses a transaction signed for another chain than the node', async () => {
		await node.start({timestamp: GENESIS_TIME, chainId: 31338});
		const p = await start(100);
		await setAutoForward(p, false);
		const sent = await send(p, 0, 31337);
		expect(sent.error?.message).toBe(
			'Transaction is for chain 31337, upstream is chain 31338',
		);
		expect(await p.storage.getTransactionHistory()).toEqual([]);
		expect(await nodeNonce()).toBe(0);
	});
});
