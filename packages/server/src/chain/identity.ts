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
	private readonly log: (message: string) => void;
	private readonly now: () => number;
	private readonly fetchIdentity: (targetUrl: string) => Promise<ChainIdentity>;
	private readonly cache = new Map<string, CacheEntry>();
	private readonly inFlight = new Map<string, Promise<ChainIdentityCheck>>();

	constructor(options?: ChainIdentityOptions) {
		this.recheckIntervalMs =
			options?.recheckIntervalMs ?? DEFAULT_RECHECK_INTERVAL_MS;
		this.log = options?.log ?? ((message) => console.log(message));
		this.now = options?.now ?? (() => Date.now());
		this.fetchIdentity = options?.fetchIdentity ?? fetchChainIdentity;
	}

	// Forget what was learned about the upstream(s): the next `ensure` asks
	// the node again. Called after an upstream error and after an explicit
	// db reset.
	invalidate(targetUrl?: string): void {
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
			if (cached && this.now() - cached.checkedAt < this.recheckIntervalMs) {
				return {identity: cached.identity, reset: false};
			}
		}

		// One check at a time per upstream: concurrent requests share it, so a
		// changed identity wipes the db once.
		const running = this.inFlight.get(targetUrl);
		if (running) {
			return running;
		}
		const check = this.check(storage, targetUrl).finally(() => {
			this.inFlight.delete(targetUrl);
		});
		this.inFlight.set(targetUrl, check);
		return check;
	}

	private async check(
		storage: MempoolStorage,
		targetUrl: string,
	): Promise<ChainIdentityCheck> {
		let identity: ChainIdentity;
		try {
			identity = await this.fetchIdentity(targetUrl);
		} catch (error) {
			this.invalidate(targetUrl);
			throw error instanceof UpstreamUnavailableError
				? error
				: new UpstreamUnavailableError(
						error instanceof Error ? error.message : String(error),
						{cause: error},
					);
		}

		const current = formatChainIdentity(identity);
		const stored = await storage.getState(CHAIN_IDENTITY_KEY);
		let reset = false;
		if (stored !== current) {
			if (stored !== null) {
				await storage.reset();
				reset = true;
				this.log(`chain identity changed (${stored} to ${current}): db reset`);
			}
			// A db without a stored identity (new, just reset, or written by an
			// older purgatory) adopts the node's identity as is.
			await storage.setState(CHAIN_IDENTITY_KEY, current);
		}

		this.cache.set(targetUrl, {identity, checkedAt: this.now()});
		return {identity, reset};
	}
}
