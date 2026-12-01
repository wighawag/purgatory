import {describe, it, expect, beforeEach} from 'vitest';
import type {RemoteSQL} from 'remote-sql';
import {createTestDatabase} from '../utils/db.js';
import {MempoolStorage} from '../../src/storage/mempool.js';
import {
	ChainIdentityGuard,
	CHAIN_IDENTITY_KEY,
	UpstreamUnavailableError,
	type ChainIdentity,
} from '../../src/chain/identity.js';
import {createServer} from '../../src/index.js';
import type {Env} from '../../src/env.js';
import {RPC_URL} from '../prool/url.js';
import {createSignedTransaction} from '../utils/tx.js';

const A: ChainIdentity = {chainId: 31337, genesisHash: '0xaaaa'};
const A_NEW_GENESIS: ChainIdentity = {chainId: 31337, genesisHash: '0xbbbb'};
const B: ChainIdentity = {chainId: 31338, genesisHash: '0xaaaa'};

async function addHeldTransaction(storage: MempoolStorage, hash: string) {
	await storage.addTransaction({
		hash: hash as `0x${string}`,
		rawTx: '0x00',
		from: '0x70997970C51812dc3A010C7d01b50e0d17dc79C8',
		to: '0x3C44CdDdB6a900fa2b585dd299e03d12FA4293BC',
		nonce: 0,
		gasPrice: 1n,
		gasLimit: 21000n,
		value: 0n,
		data: null,
		chainId: 31337,
		txType: 'legacy',
	});
}

describe('ChainIdentityGuard', () => {
	let db: RemoteSQL;
	let storage: MempoolStorage;
	let upstream: ChainIdentity | Error;
	let fetches: number;
	let clock: number;
	let logs: string[];
	let guard: ChainIdentityGuard;

	beforeEach(async () => {
		db = await createTestDatabase();
		storage = new MempoolStorage(db);
		upstream = A;
		fetches = 0;
		clock = 1_000_000;
		logs = [];
		guard = new ChainIdentityGuard({
			recheckIntervalMs: 2000,
			now: () => clock,
			log: (m) => logs.push(m),
			fetchIdentity: async () => {
				fetches++;
				// the node answers now; let concurrent callers pile up meanwhile
				const answer = upstream;
				await new Promise((r) => setTimeout(r, 5));
				if (answer instanceof Error) throw answer;
				return answer;
			},
		});
	});

	it('adopts the node identity on a db that has none, keeping its rows', async () => {
		await addHeldTransaction(storage, '0x01');
		const check = await guard.ensure(storage, 'url');
		expect(check).toEqual({identity: A, reset: false});
		expect(await storage.getState(CHAIN_IDENTITY_KEY)).toBe('31337:0xaaaa');
		expect(await storage.getPendingTransactions()).toHaveLength(1);
		expect(logs).toEqual([]);
	});

	it('keeps the db while the identity is unchanged', async () => {
		await guard.ensure(storage, 'url');
		await addHeldTransaction(storage, '0x01');
		clock += 5000;
		const check = await guard.ensure(storage, 'url');
		expect(check.reset).toBe(false);
		expect(fetches).toBe(2);
		expect(await storage.getPendingTransactions()).toHaveLength(1);
		expect(logs).toEqual([]);
	});

	it('caches the identity for the recheck interval', async () => {
		await guard.ensure(storage, 'url');
		clock += 1999;
		await guard.ensure(storage, 'url');
		expect(fetches).toBe(1);
		clock += 1;
		await guard.ensure(storage, 'url');
		expect(fetches).toBe(2);
	});

	it('asks the node again when fresh is requested', async () => {
		await guard.ensure(storage, 'url');
		await guard.ensure(storage, 'url', {fresh: true});
		expect(fetches).toBe(2);
	});

	for (const [name, next] of [
		['a new genesis on the same id', A_NEW_GENESIS],
		['a new chain id', B],
	] as const) {
		it(`wipes the db like --reset-db on ${name}`, async () => {
			await guard.ensure(storage, 'url');
			await addHeldTransaction(storage, '0x01');
			await storage.updateStatus('0x01', 'forwarded');
			await addHeldTransaction(storage, '0x02');
			await storage.setAutoForward(false);

			upstream = next;
			clock += 2000;
			const check = await guard.ensure(storage, 'url');

			expect(check).toEqual({identity: next, reset: true});
			expect(await storage.getTransactionHistory()).toEqual([]);
			// settings back to their defaults, as after --reset-db
			expect(await storage.isAutoForward()).toBe(true);
			expect(await storage.getState(CHAIN_IDENTITY_KEY)).toBe(
				`${next.chainId}:${next.genesisHash}`,
			);
			expect(logs).toEqual([
				`chain identity changed (31337:0xaaaa to ${next.chainId}:${next.genesisHash}): db reset`,
			]);
		});
	}

	it('throws and forgets the cache when the node cannot be asked', async () => {
		await guard.ensure(storage, 'url');
		upstream = new Error('connection refused');
		await expect(guard.ensure(storage, 'url', {fresh: true})).rejects.toThrow(
			UpstreamUnavailableError,
		);
		// within the recheck interval, yet asked again once the failure
		// backoff (1s) is over: the error dropped the cache
		upstream = A_NEW_GENESIS;
		clock += 1000;
		const check = await guard.ensure(storage, 'url');
		expect(check.reset).toBe(true);
		expect(fetches).toBe(3);
	});

	it('does not ask a failing node again within the failure backoff, unless fresh', async () => {
		upstream = new Error('429');
		await expect(guard.ensure(storage, 'url')).rejects.toThrow('429');
		clock += 999;
		await expect(guard.ensure(storage, 'url')).rejects.toThrow('429');
		expect(fetches).toBe(1);
		await expect(guard.ensure(storage, 'url', {fresh: true})).rejects.toThrow(
			'429',
		);
		expect(fetches).toBe(2);
	});

	it('does not serve a check started before an invalidation', async () => {
		await guard.ensure(storage, 'url');
		const old = guard.ensure(storage, 'url', {fresh: true});
		// the node is replaced while that check is in flight
		upstream = A_NEW_GENESIS;
		guard.invalidate('url');
		const after = await guard.ensure(storage, 'url', {fresh: true});
		// the older check asks again instead of using the old node's answer
		expect((await old).identity).toEqual(A_NEW_GENESIS);
		expect(fetches).toBe(4);
		expect(after.identity).toEqual(A_NEW_GENESIS);
		expect(await storage.getState(CHAIN_IDENTITY_KEY)).toBe('31337:0xbbbb');
		expect(logs).toHaveLength(1);
		// and the older answer did not refill the cache
		const cached = await guard.ensure(storage, 'url');
		expect(cached.identity).toEqual(A_NEW_GENESIS);
	});

	it('does not wipe again a db another guard already moved to the new chain (isolates)', async () => {
		await guard.ensure(storage, 'url');
		// another isolate saw the change first: wiped, stored the new identity
		// and accepted a transaction on the new chain
		await storage.reset();
		await storage.setState(CHAIN_IDENTITY_KEY, '31337:0xbbbb');
		await addHeldTransaction(storage, '0x01');

		// this guard read the old identity just before that
		class StaleRead extends MempoolStorage {
			async getState(key: Parameters<MempoolStorage['getState']>[0]) {
				return key === CHAIN_IDENTITY_KEY
					? '31337:0xaaaa'
					: super.getState(key);
			}
		}
		upstream = A_NEW_GENESIS;
		const check = await guard.ensure(new StaleRead(db), 'url', {fresh: true});

		expect(check).toEqual({identity: A_NEW_GENESIS, reset: false});
		expect(await storage.getPendingTransactions()).toHaveLength(1);
		expect(logs).toEqual([]);
	});

	it('shares one check between concurrent callers (one wipe)', async () => {
		await guard.ensure(storage, 'url');
		upstream = A_NEW_GENESIS;
		clock += 2000;
		const checks = await Promise.all([
			guard.ensure(storage, 'url'),
			guard.ensure(storage, 'url'),
			guard.ensure(storage, 'url'),
		]);
		expect(fetches).toBe(2);
		expect(checks.map((c) => c.reset)).toEqual([true, true, true]);
		expect(logs).toHaveLength(1);
	});
});

describe('chain identity in the server', () => {
	it('rechecks the identity after an upstream error on a proxied request', async () => {
		const db = await createTestDatabase();
		let fetches = 0;
		const app = createServer({
			getDB: () => db,
			// nothing listens there: the proxied request fails
			getEnv: () => ({RPC_URL: 'http://127.0.0.1:9'}) as Env,
			chainIdentity: {
				recheckIntervalMs: 60_000,
				log: () => {},
				fetchIdentity: async () => {
					fetches++;
					return A;
				},
			},
		});
		const call = () =>
			app.request('/rpc', {
				method: 'POST',
				headers: {'Content-Type': 'application/json'},
				body: JSON.stringify({
					jsonrpc: '2.0',
					id: 1,
					method: 'eth_blockNumber',
					params: [],
				}),
			});
		await call();
		await call();
		expect(fetches).toBe(2);
	});

	it('refuses a transaction, but lets reads through, when the node identity cannot be read', async () => {
		const db = await createTestDatabase();
		const app = createServer({
			getDB: () => db,
			// a live node (the shared test node), but its identity cannot be read
			getEnv: () => ({RPC_URL}) as Env,
			chainIdentity: {
				log: () => {},
				fetchIdentity: async () => {
					throw new Error('429 Too Many Requests');
				},
			},
		});
		const call = (method: string, params: unknown[] = []) =>
			app.request('/rpc', {
				method: 'POST',
				headers: {'Content-Type': 'application/json'},
				body: JSON.stringify({jsonrpc: '2.0', id: 7, method, params}),
			});

		const read = await call('eth_chainId');
		expect(read.status).toBe(200);
		expect(((await read.json()) as {result: string}).result).toBe('0x7a69');

		const raw = await createSignedTransaction({nonce: 0, chainId: 31337});
		const sent = await call('eth_sendRawTransaction', [raw]);
		expect(sent.status).toBe(502);
		const json = (await sent.json()) as {id: number; error: {message: string}};
		expect(json.id).toBe(7);
		expect(json.error.message).toMatch(/^Upstream unavailable: 429/);
		expect(await new MempoolStorage(db).getTransactionHistory()).toEqual([]);
	});
});
