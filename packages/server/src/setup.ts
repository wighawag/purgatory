import {MiddlewareHandler} from 'hono/types';
import {ServerOptions} from './types.js';
import {Env} from './env.js';
import {MempoolStorage} from './storage/mempool.js';
import {ChainIdentityGuard} from './chain/identity.js';

export type SetupOptions<CustomEnv extends Env> = {
	serverOptions: ServerOptions<CustomEnv>;
};

export type Config<CustomEnv extends Env> = {
	storage: MempoolStorage;
	env: CustomEnv;
	chainIdentity: ChainIdentityGuard;
};

declare module 'hono' {
	interface ContextVariableMap {
		config: Config<Env>; // We cannot use generics here, but that is fine as server code is expected to only use Env
	}
}

// One guard per server (per createServer options), shared by every route, so
// the upstream's identity is cached once and a changed chain wipes the db once.
const guards = new WeakMap<object, ChainIdentityGuard>();

export function getChainIdentityGuard<CustomEnv extends Env>(
	serverOptions: ServerOptions<CustomEnv>,
): ChainIdentityGuard {
	let guard = guards.get(serverOptions);
	if (!guard) {
		guard = new ChainIdentityGuard(serverOptions.chainIdentity);
		guards.set(serverOptions, guard);
	}
	return guard;
}

export function setup<CustomEnv extends Env>(
	options: SetupOptions<CustomEnv>,
): MiddlewareHandler {
	const {getDB, getEnv} = options.serverOptions;
	const chainIdentity = getChainIdentityGuard(options.serverOptions);

	return async (c, next) => {
		const env = getEnv(c);
		const db = getDB(c);
		const storage = new MempoolStorage(db);

		c.set('config', {
			storage,
			env,
			chainIdentity,
		});

		return next();
	};
}
