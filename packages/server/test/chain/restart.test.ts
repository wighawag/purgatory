import {describe, it, expect, beforeEach, afterEach} from 'vitest';
import {mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {createClient} from '@libsql/client';
import {RemoteLibSQL} from 'remote-sql-libsql';
import {privateKeyToAccount} from 'viem/accounts';
import {createServer} from '../../src/index.js';
import {MempoolStorage} from '../../src/storage/mempool.js';
import {CHAIN_IDENTITY_KEY} from '../../src/chain/identity.js';
import type {Env} from '../../src/env.js';
import {createSignedTransaction} from '../utils/tx.js';
import {TEST_PRIVATE_KEY, TEST_RECIPIENT} from '../setup.js';
import {NODE_URL, ReplaceableNode, type NodeOptions} from './node.js';

// A purgatory running in front of a node that is restarted or replaced
// behind it, on a persistent (file) db.

const SENDER = privateKeyToAccount(TEST_PRIVATE_KEY).address;
const GENESIS_TIME = 1_700_000_000;

type Purgatory = {
	app: ReturnType<typeof createServer>;
	storage: MempoolStorage;
	logs: string[];
	close: () => void;
};

describe('purgatory keyed by chain identity, node restarted behind it', () => {
	let dir: string;
	let node: ReplaceableNode;
	let running: Purgatory[];

	async function startPurgatory(recheckIntervalMs: number): Promise<Purgatory> {
		const client = createClient({url: `file:${join(dir, 'purgatory.db')}`});
		const db = new RemoteLibSQL(client);
		const storage = new MempoolStorage(db);
		await storage.setup();
		const logs: string[] = [];
		const app = createServer({
			getDB: () => db,
			getEnv: () => ({RPC_URL: NODE_URL, DEV: 'true'}) as Env,
			chainIdentity: {recheckIntervalMs, log: (m) => logs.push(m)},
		});
		const p = {app, storage, logs, close: () => client.close()};
		running.push(p);
		return p;
	}

	async function rpc<T = unknown>(
		p: Purgatory,
		method: string,
		params: unknown[] = [],
	): Promise<{result?: T; error?: {message: string}}> {
		const res = await p.app.request('/rpc', {
			method: 'POST',
			headers: {'Content-Type': 'application/json'},
			body: JSON.stringify({jsonrpc: '2.0', id: 1, method, params}),
		});
		return res.json() as Promise<{result?: T; error?: {message: string}}>;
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
		await p.app.request('/api/mempool/auto-forward', {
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
		for (const p of running) p.close();
		await node.stop();
		rmSync(dir, {recursive: true, force: true});
	});

	it('keeps held transactions and history across a node restart with the same identity', async () => {
		const persistent = {
			timestamp: GENESIS_TIME,
			stateFile: join(dir, 'anvil-state.json'),
		};
		await node.start(persistent);
		const p = await startPurgatory(100);
		const {forwardedHash, heldHash} = await forwardedAndHeld(p);
		const identity = await p.storage.getState(CHAIN_IDENTITY_KEY);
		expect(identity).toMatch(/^31337:0x[0-9a-f]{64}$/);

		await replaceNode(persistent);
		await new Promise((r) => setTimeout(r, 150));
		expect((await rpc(p, 'eth_blockNumber')).error).toBeUndefined();

		expect(p.logs).toEqual([]);
		expect(await p.storage.getState(CHAIN_IDENTITY_KEY)).toBe(identity);
		expect((await p.storage.getTransaction(forwardedHash))?.status).toBe(
			'forwarded',
		);
		expect((await p.storage.getTransaction(heldHash))?.status).toBe('pending');

		// and across a purgatory restart on the same db
		p.close();
		const again = await startPurgatory(100);
		expect((await rpc(again, 'eth_blockNumber')).error).toBeUndefined();
		expect(again.logs).toEqual([]);
		expect(await again.storage.getTransactionHistory()).toHaveLength(2);

		// the held transaction is still valid on this chain
		const flushed = await again.app.request('/api/mempool/flush', {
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
			const p = await startPurgatory(100);
			await forwardedAndHeld(p);
			const before = await p.storage.getState(CHAIN_IDENTITY_KEY);

			await replaceNode(next);
			await new Promise((r) => setTimeout(r, 150));
			expect((await rpc(p, 'eth_blockNumber')).error).toBeUndefined();

			const after = await p.storage.getState(CHAIN_IDENTITY_KEY);
			expect(after).not.toBe(before);
			expect(after).toMatch(new RegExp(`^${next.chainId ?? 31337}:0x`));
			expect(p.logs).toEqual([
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
		const p = await startPurgatory(60_000);
		await setAutoForward(p, false);
		const held = await send(p, 0);
		expect(held.error).toBeUndefined();

		// same id, new genesis, no request in between
		await replaceNode({timestamp: GENESIS_TIME + 1});

		const include = await p.app.request(`/api/mempool/include/${held.result}`, {
			method: 'POST',
		});
		expect(include.status).toBe(400);
		expect(((await include.json()) as any).error).toMatch(/not found/);

		const flush = await p.app.request('/api/mempool/flush', {method: 'POST'});
		expect(((await flush.json()) as any).data).toEqual({
			forwarded: 0,
			failed: 0,
		});

		expect(await nodeNonce()).toBe(0);
		expect(p.logs).toHaveLength(1);
	});

	it('keeps held transactions and forwards nothing while the node is down', async () => {
		await node.start({timestamp: GENESIS_TIME});
		const p = await startPurgatory(100);
		await setAutoForward(p, false);
		const held = await send(p, 0);
		expect(held.error).toBeUndefined();
		await node.stop();

		const include = await p.app.request(`/api/mempool/include/${held.result}`, {
			method: 'POST',
		});
		expect(include.status).toBe(502);
		expect(((await include.json()) as any).error).toMatch(
			/^Upstream unavailable/,
		);

		const batch = await p.app.request('/api/mempool/include-batch', {
			method: 'POST',
			headers: {'Content-Type': 'application/json'},
			body: JSON.stringify({hashes: [held.result]}),
		});
		expect(batch.status).toBe(502);

		const flush = await p.app.request('/api/mempool/flush', {method: 'POST'});
		expect(((await flush.json()) as any).data).toEqual({
			forwarded: 0,
			failed: 1,
		});

		expect((await p.storage.getTransaction(held.result as any))?.status).toBe(
			'pending',
		);
		expect(p.logs).toEqual([]);
	});

	it('refuses a transaction signed for another chain than the node', async () => {
		await node.start({timestamp: GENESIS_TIME, chainId: 31338});
		const p = await startPurgatory(100);
		await setAutoForward(p, false);
		const sent = await send(p, 0, 31337);
		expect(sent.error?.message).toBe(
			'Transaction is for chain 31337, upstream is chain 31338',
		);
		expect(await p.storage.getTransactionHistory()).toEqual([]);
		expect(await nodeNonce()).toBe(0);
	});
});
