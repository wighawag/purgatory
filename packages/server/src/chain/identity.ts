import type {MempoolStorage} from '../storage/mempool.js';

// A chain is identified by its id AND its genesis block: a dev node restarted
// on the same id (a new hardhat run, a new anvil) is a different chain whose
// accounts, nonces and contracts have nothing in common with the old one.
export type ChainIdentity = {
	chainId: number;
	genesisHash: string;
};

export type ChainIdentityCheck = {
	identity: ChainIdentity;
	// true when the stored identity differed and the db was wiped
	reset: boolean;
};

export type ChainIdentityOptions = {
	// How long a successful check is trusted before the upstream is asked again.
	recheckIntervalMs?: number;
	// Where the "db reset" line goes (defaults to console.log).
	log?: (message: string) => void;
	// Injectable for tests.
	now?: () => number;
	fetchIdentity?: (targetUrl: string) => Promise<ChainIdentity>;
};

export const CHAIN_IDENTITY_KEY = 'chain_identity';
export const DEFAULT_RECHECK_INTERVAL_MS = 2000;

export function formatChainIdentity(identity: ChainIdentity): string {
	return `${identity.chainId}:${identity.genesisHash.toLowerCase()}`;
}

export class UpstreamUnavailableError extends Error {
	constructor(message: string, options?: {cause?: unknown}) {
		super(message, options);
		this.name = 'UpstreamUnavailableError';
	}
}

async function rpcCall<T>(
	targetUrl: string,
	method: string,
	params: unknown[],
): Promise<T> {
	let response: Response;
	try {
		response = await fetch(targetUrl, {
			method: 'POST',
			headers: {'Content-Type': 'application/json'},
			body: JSON.stringify({jsonrpc: '2.0', id: 1, method, params}),
		});
	} catch (error) {
		throw new UpstreamUnavailableError(
			`upstream ${targetUrl} unreachable: ${error instanceof Error ? error.message : String(error)}`,
			{cause: error},
		);
	}
	if (!response.ok) {
		throw new UpstreamUnavailableError(
			`upstream ${targetUrl} answered ${method} with ${response.status} ${response.statusText}`,
		);
	}
	let json: {result?: T; error?: {message?: string}};
	try {
		json = await response.json();
	} catch (error) {
		throw new UpstreamUnavailableError(
			`upstream ${targetUrl} answered ${method} with invalid JSON`,
			{cause: error},
		);
	}
	if (json.error || json.result === undefined || json.result === null) {
		throw new UpstreamUnavailableError(
			`upstream ${targetUrl} failed ${method}: ${json.error?.message ?? 'no result'}`,
		);
	}
	return json.result;
}

export async function fetchChainIdentity(
	targetUrl: string,
): Promise<ChainIdentity> {
	const [chainIdHex, genesis] = await Promise.all([
		rpcCall<string>(targetUrl, 'eth_chainId', []),
		rpcCall<{hash?: string}>(targetUrl, 'eth_getBlockByNumber', ['0x0', false]),
	]);
	const chainId = Number(chainIdHex);
	if (!Number.isSafeInteger(chainId) || !genesis.hash) {
		throw new UpstreamUnavailableError(
			`upstream ${targetUrl} returned an unusable chain identity (chainId ${chainIdHex}, genesis ${genesis.hash})`,
		);
	}
	return {chainId, genesisHash: genesis.hash.toLowerCase()};
}

type CacheEntry = {
	identity: ChainIdentity;
	checkedAt: number;
	generation: number;
};

type FailureEntry = {
	error: UpstreamUnavailableError;
	failedAt: number;
};

type RunningCheck = {
	promise: Promise<ChainIdentityCheck>;
	generation: number;
};

// Keeps purgatory's db bound to the chain its upstream serves.
//
// The upstream's identity is read at most every `recheckIntervalMs` per RPC
// URL, and again after any upstream error (`invalidate`). The identity is
// stored in MempoolState under `chain_identity`; when the node turns out to
// serve another chain, the db is wiped exactly as `--reset-db` does (held
// transactions and history) and the new identity is stored.
export class ChainIdentityGuard {
	private readonly recheckIntervalMs: number;
	private readonly failureBackoffMs: number;
	private readonly log: (message: string) => void;
	private readonly now: () => number;
	private readonly fetchIdentity: (targetUrl: string) => Promise<ChainIdentity>;
	private readonly cache = new Map<string, CacheEntry>();
	private readonly failures = new Map<string, FailureEntry>();
	private readonly running = new Map<string, RunningCheck>();
	// Bumped by `invalidate`: a check started before it neither fills the
	// cache nor serves callers that come after it.
	private generation = 0;

	constructor(options?: ChainIdentityOptions) {
		this.recheckIntervalMs =
			options?.recheckIntervalMs ?? DEFAULT_RECHECK_INTERVAL_MS;
		// A failed read is not retried for this long by cached callers, so a
		// rate-limited or down upstream is not asked twice more per request.
		this.failureBackoffMs = Math.min(this.recheckIntervalMs, 1000);
		this.log = options?.log ?? ((message) => console.log(message));
		this.now = options?.now ?? (() => Date.now());
		this.fetchIdentity = options?.fetchIdentity ?? fetchChainIdentity;
	}

	// Forget what was learned about the upstream(s): the next `ensure` asks
	// the node again. Called after an upstream error and after an explicit
	// db reset.
	invalidate(targetUrl?: string): void {
		this.generation++;
		if (targetUrl === undefined) {
			this.cache.clear();
		} else {
			this.cache.delete(targetUrl);
		}
	}

	// Resolve the upstream's identity and reconcile the db with it.
	// `fresh: true` skips the cache (used before forwarding held transactions).
	// Throws UpstreamUnavailableError when the node cannot be asked.
	async ensure(
		storage: MempoolStorage,
		targetUrl: string,
		options?: {fresh?: boolean},
	): Promise<ChainIdentityCheck> {
		if (!options?.fresh) {
			const cached = this.cache.get(targetUrl);
			if (
				cached &&
				cached.generation === this.generation &&
				this.now() - cached.checkedAt < this.recheckIntervalMs
			) {
				return {identity: cached.identity, reset: false};
			}
			const failure = this.failures.get(targetUrl);
			if (failure && this.now() - failure.failedAt < this.failureBackoffMs) {
				throw failure.error;
			}
		}

		// Concurrent callers share one check (one wipe), unless the upstream
		// was invalidated since it started: its answer may be the old node's.
		const running = this.running.get(targetUrl);
		if (running && running.generation === this.generation) {
			return running.promise;
		}
		const entry: RunningCheck = {
			generation: this.generation,
			promise: this.check(storage, targetUrl, this.generation).finally(() => {
				if (this.running.get(targetUrl) === entry) {
					this.running.delete(targetUrl);
				}
			}),
		};
		this.running.set(targetUrl, entry);
		return entry.promise;
	}

	private async check(
		storage: MempoolStorage,
		targetUrl: string,
		generation: number,
		attempt: number = 0,
	): Promise<ChainIdentityCheck> {
		let identity: ChainIdentity;
		try {
			identity = await this.fetchIdentity(targetUrl);
		} catch (error) {
			const unavailable =
				error instanceof UpstreamUnavailableError
					? error
					: new UpstreamUnavailableError(
							error instanceof Error ? error.message : String(error),
							{cause: error},
						);
			this.cache.delete(targetUrl);
			this.failures.set(targetUrl, {
				error: unavailable,
				failedAt: this.now(),
			});
			throw unavailable;
		}
		this.failures.delete(targetUrl);

		// Invalidated while asking: the answer may be the replaced node's.
		// Never let it touch the db; ask again (bounded).
		if (generation !== this.generation && attempt < 3) {
			return this.check(storage, targetUrl, this.generation, attempt + 1);
		}

		const current = formatChainIdentity(identity);
		const stored = await storage.getState(CHAIN_IDENTITY_KEY);
		let reset = false;
		if (stored === null) {
			// A db without a stored identity (new, just reset, or written by an
			// older purgatory) adopts the node's identity as is.
			await storage.setState(CHAIN_IDENTITY_KEY, current);
		} else if (stored !== current) {
			// Claim the change first, so that of several checks sharing this db
			// (another isolate, a concurrent check) only one wipes it.
			if (
				await storage.compareAndSetState(CHAIN_IDENTITY_KEY, stored, current)
			) {
				await storage.reset();
				await storage.setState(CHAIN_IDENTITY_KEY, current);
				reset = true;
				this.log(`chain identity changed (${stored} to ${current}): db reset`);
			}
		}

		if (generation === this.generation) {
			this.cache.set(targetUrl, {identity, checkedAt: this.now(), generation});
		}
		return {identity, reset};
	}
}
