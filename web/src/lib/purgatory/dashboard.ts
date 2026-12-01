/**
 * The dashboard's state and actions, as stores (components only render).
 *
 * Polling: transactions (pending or history, and the hidden list) every 2 s,
 * stats and settings every 5 s. Every action refreshes what it changed. API
 * errors go to `notify` (a toast), never swallowed; a polling error is
 * reported once per distinct message, and `connectionError` holds it until a
 * poll succeeds again.
 */
import {derived, get, writable, type Readable} from 'svelte/store';
import type {
	MempoolApi,
	MempoolSettings,
	MempoolStats,
	TransactionInfo,
} from './api';
import {gweiToWei, nonceConflicts} from './format';

export type View = 'pending' | 'history';

export type DashboardOptions = {
	api: MempoolApi;
	/** shows an error to the user */
	notifyError: (message: string) => void;
	/** shows a success to the user */
	notifySuccess?: (message: string) => void;
	transactionsIntervalMs?: number;
	statsIntervalMs?: number;
	/** injectable for tests */
	setInterval?: (fn: () => void, ms: number) => unknown;
	clearInterval?: (id: unknown) => void;
};

function message(error: unknown): string {
	return error instanceof Error ? error.message : String(error);
}

export function createDashboard(options: DashboardOptions) {
	const {api, notifyError} = options;
	const notifySuccess = options.notifySuccess ?? (() => {});
	const every = options.setInterval ?? ((fn, ms) => setInterval(fn, ms));
	const cancel =
		options.clearInterval ??
		((id) => clearInterval(id as ReturnType<typeof setInterval>));

	const view = writable<View>('pending');
	const transactions = writable<TransactionInfo[]>([]);
	const hidden = writable<TransactionInfo[]>([]);
	const stats = writable<MempoolStats | undefined>(undefined);
	const settings = writable<MempoolSettings | undefined>(undefined);
	const connectionError = writable<string | undefined>(undefined);
	/** hashes with an action in flight */
	const busy = writable<Set<string>>(new Set());

	const conflicts: Readable<Set<string>> = derived(transactions, ($txs) =>
		nonceConflicts($txs),
	);

	// the last error of each poll, so a failure is reported once, not on
	// every tick, and one poll succeeding does not hide the other's failure
	const pollErrors: Record<'transactions' | 'status', string | undefined> = {
		transactions: undefined,
		status: undefined,
	};
	function pollFailed(poll: keyof typeof pollErrors, error: unknown) {
		const text = message(error);
		const known = Object.values(pollErrors).includes(text);
		pollErrors[poll] = text;
		if (!known) notifyError(text);
		connectionError.set(text);
	}
	function pollSucceeded(poll: keyof typeof pollErrors) {
		pollErrors[poll] = undefined;
		connectionError.set(pollErrors.transactions ?? pollErrors.status);
	}

	async function refreshTransactions() {
		try {
			const [list, hiddenList] = await Promise.all([
				get(view) === 'pending' ? api.pending() : api.history(),
				api.hidden(),
			]);
			transactions.set(list);
			hidden.set(hiddenList);
			pollSucceeded('transactions');
		} catch (error) {
			pollFailed('transactions', error);
		}
	}

	async function refreshStatus() {
		try {
			const [s, st] = await Promise.all([api.stats(), api.state()]);
			stats.set(s);
			settings.set(st);
			pollSucceeded('status');
		} catch (error) {
			pollFailed('status', error);
		}
	}

	function refreshAll() {
		return Promise.all([refreshTransactions(), refreshStatus()]);
	}

	/** run an action, report its error, then refresh */
	async function act(
		run: () => Promise<unknown>,
		success?: string,
		hash?: string,
	): Promise<boolean> {
		if (hash) busy.update((b) => new Set(b).add(hash));
		try {
			await run();
			if (success) notifySuccess(success);
			return true;
		} catch (error) {
			notifyError(message(error));
			return false;
		} finally {
			if (hash)
				busy.update((b) => {
					const next = new Set(b);
					next.delete(hash);
					return next;
				});
			await refreshAll();
		}
	}

	const timers: unknown[] = [];

	return {
		view: {subscribe: view.subscribe},
		transactions: {subscribe: transactions.subscribe},
		hidden: {subscribe: hidden.subscribe},
		stats: {subscribe: stats.subscribe},
		settings: {subscribe: settings.subscribe},
		conflicts,
		connectionError: {subscribe: connectionError.subscribe},
		busy: {subscribe: busy.subscribe},

		/** start polling (call from the page's onMount; returns stop) */
		start(): () => void {
			void refreshAll();
			timers.push(
				every(
					() => void refreshTransactions(),
					options.transactionsIntervalMs ?? 2000,
				),
				every(() => void refreshStatus(), options.statsIntervalMs ?? 5000),
			);
			return () => {
				for (const id of timers.splice(0)) cancel(id);
			};
		},

		refresh: refreshAll,

		setView(next: View) {
			view.set(next);
			transactions.set([]);
			void refreshTransactions();
		},

		include: (hash: string) =>
			act(() => api.include(hash), 'Transaction forwarded', hash),
		drop: (hash: string) => act(() => api.drop(hash), undefined, hash),
		hide: (hash: string) => act(() => api.hide(hash), undefined, hash),
		restore: (hash: string) => act(() => api.restore(hash), undefined, hash),

		flush: () =>
			act(async () => {
				const {forwarded, failed} = await api.flush();
				if (failed > 0) {
					throw new Error(`Flush: ${forwarded} forwarded, ${failed} failed`);
				}
				notifySuccess(`Flush: ${forwarded} forwarded`);
			}),
		clear: () =>
			act(async () => {
				const {cleared} = await api.clear();
				notifySuccess(`Cleared ${cleared} pending transaction(s)`);
			}),

		setAutoForward: (enabled: boolean) =>
			act(() => api.setAutoForward(enabled)),
		setReplacementMode: (enabled: boolean) =>
			act(() => api.setReplacementMode(enabled)),
		setReplacementBump: (percent: number) => {
			if (!Number.isFinite(percent) || percent < 0 || percent > 1000) {
				notifyError('The bump must be a number between 0 and 1000');
				return Promise.resolve(false);
			}
			return act(() => api.setReplacementBump(percent));
		},
		/** `gwei` as typed by the user */
		setMinGasPriceGwei: (gwei: string) => {
			const wei = gweiToWei(gwei);
			if (wei === undefined) {
				notifyError(`Invalid gas price: ${gwei}`);
				return Promise.resolve(false);
			}
			return act(() => api.setMinGasPrice(wei));
		},
	};
}

export type Dashboard = ReturnType<typeof createDashboard>;
