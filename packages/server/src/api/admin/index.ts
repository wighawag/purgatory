import {Hono} from 'hono';
import {ServerOptions} from '../../types.js';
import {setup} from '../../setup.js';
import {Env} from '../../env.js';
import type {Hash, Address} from 'viem';

export function getAdminAPI<CustomEnv extends Env>(
	options: ServerOptions<CustomEnv>,
) {
	const app = new Hono<{Bindings: CustomEnv}>()
		.use(setup({serverOptions: options}))
		.post('/reset-db', async (c) => {
			const config = c.get('config');
			const env = config.env;
			const storage = config.storage;

			if (!(env as any).DEV) {
				throw new Error(`can only reset db in dev mode `);
			}
			await storage.reset();
			// The stored chain identity went with the reset: ask the node again.
			config.chainIdentity.invalidate();
			return c.json({success: true});
		})
		// Check now that the db belongs to the upstream's chain (wiping it if
		// not). The same check runs on its own before RPC requests and before
		// forwarding held transactions; this lets a host run it on start.
		.post('/check-chain-identity', async (c) => {
			const config = c.get('config');
			const targetUrl = config.env.RPC_URL;
			if (!targetUrl) {
				return c.json({success: false, error: 'RPC_URL not configured'}, 500);
			}
			try {
				const {identity, reset} = await config.chainIdentity.ensure(
					config.storage,
					targetUrl,
					{fresh: true},
				);
				return c.json({success: true, identity, reset});
			} catch (error) {
				return c.json(
					{
						success: false,
						error: error instanceof Error ? error.message : String(error),
					},
					502,
				);
			}
		})
		.post('/setup-db', async (c) => {
			const config = c.get('config');
			const env = config.env;
			const storage = config.storage;

			await storage.setup();
			return c.json({success: true});
		})
		.post('/tx/hide', async (c) => {
			const config = c.get('config');
			const storage = config.storage;
			const body = await c.req.json<{hash: Hash}>();

			if (!body.hash) {
				return c.json({error: 'hash is required'}, 400);
			}

			await storage.hideTransaction(body.hash);
			return c.json({success: true, hash: body.hash});
		})
		.post('/tx/restore', async (c) => {
			const config = c.get('config');
			const storage = config.storage;
			const body = await c.req.json<{hash: Hash}>();

			if (!body.hash) {
				return c.json({error: 'hash is required'}, 400);
			}

			await storage.restoreTransaction(body.hash);
			return c.json({success: true, hash: body.hash});
		})
		.get('/tx/hidden', async (c) => {
			const config = c.get('config');
			const storage = config.storage;
			const address = c.req.query('address') as Address | undefined;

			const hidden = await storage.getHiddenTransactions(address);
			return c.json({transactions: hidden});
		});

	return app;
}
