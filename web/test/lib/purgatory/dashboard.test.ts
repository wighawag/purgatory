import {describe, it, expect, vi} from 'vitest';
import {get} from 'svelte/store';
import {createDashboard} from '../../../src/lib/purgatory/dashboard';
import {
	createMempoolApi,
	type MempoolApi,
	type TransactionInfo,
} from '../../../src/lib/purgatory/api';

function fakeApi(overrides: Partial<MempoolApi> = {}): MempoolApi {
	const tx: TransactionInfo = {
		hash: '0x01',
		from: '0xa',
		to: null,
		nonce: 0,
		gasPrice: '0x1',
		gasLimit: '0x5208',
		value: '0x0',
		data: null,
		status: 'pending',
		createdAt: 1,
	};
	return {
		state: vi.fn(async () => ({
			minGasPrice: '0x0',
			autoForward: true,
			replacementEnabled: false,
			minReplacementBump: 10,
		})),
		stats: vi.fn(async () => ({
			totalPending: 1,
			totalForwarded: 0,
			totalDropped: 0,
			uniqueSenders: 1,
		})),
		pending: vi.fn(async () => [tx, {...tx, hash: '0x02'}]),
		history: vi.fn(async () => [{...tx, status: 'forwarded'}]),
		hidden: vi.fn(async () => []),
		setAutoForward: vi.fn(async () => ({})),
		setReplacementMode: vi.fn(async () => ({})),
		setReplacementBump: vi.fn(async () => ({})),
		setMinGasPrice: vi.fn(async () => ({})),
		include: vi.fn(async () => ({})),
		drop: vi.fn(async () => ({})),
		hide: vi.fn(async () => ({})),
		restore: vi.fn(async () => ({})),
		flush: vi.fn(async () => ({forwarded: 2, failed: 0})),
		clear: vi.fn(async () => ({cleared: 2})),
		...overrides,
	} as MempoolApi;
}

function setup(api = fakeApi()) {
	const errors: string[] = [];
	const timers: {fn: () => void; ms: number}[] = [];
	const dashboard = createDashboard({
		api,
		notifyError: (m) => errors.push(m),
		setInterval: (fn, ms) => timers.push({fn, ms}) - 1,
		clearInterval: () => {},
	});
	return {dashboard, api, errors, timers};
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe('dashboard', () => {
	it('loads everything on start and polls at 2 s and 5 s', async () => {
		const {dashboard, timers} = setup();
		dashboard.start();
		await flush();
		expect(get(dashboard.transactions)).toHaveLength(2);
		expect(get(dashboard.stats)?.totalPending).toBe(1);
		expect(get(dashboard.settings)?.autoForward).toBe(true);
		expect(timers.map((t) => t.ms).sort()).toEqual([2000, 5000]);
	});

	it('highlights nonce conflicts computed from the list', async () => {
		const {dashboard} = setup();
		await dashboard.refresh();
		expect([...get(dashboard.conflicts)]).toEqual(['0xa:0']);
	});

	it('switches between pending and history', async () => {
		const {dashboard, api} = setup();
		dashboard.setView('history');
		await flush();
		expect(api.history).toHaveBeenCalled();
		expect(get(dashboard.transactions)[0].status).toBe('forwarded');
	});

	it('runs actions and refreshes after them', async () => {
		const {dashboard, api} = setup();
		await dashboard.include('0x01');
		await dashboard.drop('0x01');
		await dashboard.hide('0x01');
		await dashboard.restore('0x01');
		await dashboard.setAutoForward(false);
		await dashboard.setReplacementMode(true);
		await dashboard.setReplacementBump(20);
		await dashboard.flush();
		await dashboard.clear();
		expect(api.include).toHaveBeenCalledWith('0x01');
		expect(api.drop).toHaveBeenCalledWith('0x01');
		expect(api.hide).toHaveBeenCalledWith('0x01');
		expect(api.restore).toHaveBeenCalledWith('0x01');
		expect(api.setAutoForward).toHaveBeenCalledWith(false);
		expect(api.setReplacementMode).toHaveBeenCalledWith(true);
		expect(api.setReplacementBump).toHaveBeenCalledWith(20);
		expect(api.flush).toHaveBeenCalled();
		expect(api.clear).toHaveBeenCalled();
		expect(api.pending).toHaveBeenCalledTimes(9);
	});

	it('converts the minimum gas price from gwei, refusing invalid input', async () => {
		const {dashboard, api, errors} = setup();
		await dashboard.setMinGasPriceGwei('1.5');
		expect(api.setMinGasPrice).toHaveBeenCalledWith('1500000000');
		expect(await dashboard.setMinGasPriceGwei('abc')).toBe(false);
		expect(errors).toEqual(['Invalid gas price: abc']);
		expect(await dashboard.setReplacementBump(5000)).toBe(false);
	});

	it('shows API errors instead of swallowing them', async () => {
		const {dashboard, errors} = setup(
			fakeApi({
				include: vi.fn(async () => {
					throw new Error('Transaction already forwarded');
				}),
				flush: vi.fn(async () => ({forwarded: 1, failed: 1})),
			}),
		);
		expect(await dashboard.include('0x01')).toBe(false);
		await dashboard.flush();
		expect(errors).toEqual([
			'Transaction already forwarded',
			'Flush: 1 forwarded, 1 failed',
		]);
	});

	it('reports a polling error once, and clears it when polling recovers', async () => {
		let down = true;
		const {dashboard, errors} = setup(
			fakeApi({
				pending: vi.fn(async () => {
					if (down) throw new Error('purgatory unreachable: fetch failed');
					return [];
				}),
			}),
		);
		await dashboard.refresh();
		await dashboard.refresh();
		expect(errors).toEqual(['purgatory unreachable: fetch failed']);
		expect(get(dashboard.connectionError)).toBe(
			'purgatory unreachable: fetch failed',
		);
		down = false;
		await dashboard.refresh();
		expect(get(dashboard.connectionError)).toBeUndefined();
	});
});

describe('api client', () => {
	it('uses relative /api/mempool URLs and unwraps data', async () => {
		const calls: [string, RequestInit | undefined][] = [];
		const api = createMempoolApi(async (input, init) => {
			calls.push([input, init]);
			return new Response(JSON.stringify({success: true, data: {cleared: 3}}));
		});
		expect(await api.clear()).toEqual({cleared: 3});
		await api.setAutoForward(false);
		expect(calls[0][0]).toBe('/api/mempool/clear');
		expect(calls[0][1]?.method).toBe('DELETE');
		expect(calls[1][0]).toBe('/api/mempool/auto-forward');
		expect(calls[1][1]?.body).toBe('{"enabled":false}');
	});

	it('throws the API error message', async () => {
		const api = createMempoolApi(
			async () =>
				new Response(
					JSON.stringify({success: false, error: 'Transaction not found'}),
					{status: 404},
				),
		);
		await expect(api.drop('0x00')).rejects.toThrow('Transaction not found');
	});
});
