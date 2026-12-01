/**
 * Client for purgatory's REST API (`/api/mempool/*`), the same API scripts
 * use. Relative URLs: the dashboard is served by purgatory itself.
 */

export type TransactionInfo = {
	hash: string;
	from: string;
	to: string | null;
	nonce: number;
	/** hex wei: gasPrice, else maxFeePerGas */
	gasPrice: string;
	maxFeePerGas?: string;
	maxPriorityFee?: string;
	gasLimit: string;
	/** hex wei */
	value: string;
	data: string | null;
	status: 'pending' | 'forwarded' | 'dropped' | 'replaced' | string;
	createdAt: number;
	forwardedAt?: number;
	droppedAt?: number;
	dropReason?: string;
};

export type MempoolSettings = {
	/** hex wei */
	minGasPrice: string;
	autoForward: boolean;
	replacementEnabled: boolean;
	minReplacementBump: number;
};

export type MempoolStats = {
	totalPending: number;
	totalForwarded: number;
	totalDropped: number;
	oldestPendingAge?: number;
	uniqueSenders: number;
};

export type FetchLike = (
	input: string,
	init?: RequestInit,
) => Promise<Response>;

type ApiResponse<T> = {success: boolean; data?: T; error?: string};

export class ApiError extends Error {
	constructor(
		message: string,
		readonly status: number,
	) {
		super(message);
		this.name = 'ApiError';
	}
}

export function createMempoolApi(fetchFn: FetchLike, base = '/api/mempool') {
	async function call<T>(
		method: 'GET' | 'POST' | 'DELETE',
		path: string,
		body?: unknown,
	): Promise<T> {
		let response: Response;
		try {
			response = await fetchFn(`${base}${path}`, {
				method,
				headers:
					body === undefined ? undefined : {'Content-Type': 'application/json'},
				body: body === undefined ? undefined : JSON.stringify(body),
			});
		} catch (error) {
			throw new ApiError(
				`purgatory unreachable: ${error instanceof Error ? error.message : String(error)}`,
				0,
			);
		}
		let json: ApiResponse<T> | undefined;
		try {
			json = (await response.json()) as ApiResponse<T>;
		} catch {
			json = undefined;
		}
		if (!response.ok || !json || !json.success) {
			const message =
				json?.error ??
				(json as {errors?: {message?: string}[]} | undefined)?.errors?.[0]
					?.message ??
				`${response.status} ${response.statusText}`;
			throw new ApiError(message, response.status);
		}
		return json.data as T;
	}

	return {
		state: () => call<MempoolSettings>('GET', '/state'),
		stats: () => call<MempoolStats>('GET', '/stats'),
		pending: () => call<TransactionInfo[]>('GET', '/pending'),
		history: (limit = 100) =>
			call<TransactionInfo[]>('GET', `/history?limit=${limit}`),
		hidden: () => call<TransactionInfo[]>('GET', '/hidden'),
		setAutoForward: (enabled: boolean) =>
			call('POST', '/auto-forward', {enabled}),
		setReplacementMode: (enabled: boolean) =>
			call('POST', '/replacement-mode', {enabled}),
		setReplacementBump: (percent: number) =>
			call('POST', '/replacement-bump', {percent}),
		/** decimal wei */
		setMinGasPrice: (wei: string) =>
			call('POST', '/gas-price', {minGasPrice: wei}),
		include: (hash: string) => call('POST', `/include/${hash}`),
		drop: (hash: string) => call('POST', `/drop/${hash}`),
		hide: (hash: string) => call('POST', `/hide/${hash}`),
		restore: (hash: string) => call('POST', `/restore/${hash}`),
		flush: () => call<{forwarded: number; failed: number}>('POST', '/flush'),
		clear: () => call<{cleared: number}>('DELETE', '/clear'),
	};
}

export type MempoolApi = ReturnType<typeof createMempoolApi>;
