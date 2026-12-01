import {spawn, type ChildProcess} from 'node:child_process';
import {RPC_PORT} from '../prool/url.js';

// A dev node that the tests can stop and replace behind a running purgatory,
// always on the same URL (the node pane restarted alone).
//
// Port: PURGATORY_TEST_NODE_PORT, else the shared test node's port + 1.
export const NODE_PORT = Number(
	process.env.PURGATORY_TEST_NODE_PORT || RPC_PORT + 1,
);
export const NODE_URL = `http://127.0.0.1:${NODE_PORT}`;

export type NodeOptions = {
	chainId?: number;
	// The genesis timestamp: anvil's block 0 hash follows it, so the same
	// timestamp gives the same genesis and another one a new chain.
	timestamp?: number;
	// anvil --state: load on start, dump on exit (a persistent node).
	stateFile?: string;
};

export class ReplaceableNode {
	private child: ChildProcess | undefined;

	async start(options: NodeOptions = {}): Promise<void> {
		if (this.child) {
			throw new Error('node already running');
		}
		const args = [
			'--port',
			String(NODE_PORT),
			'--chain-id',
			String(options.chainId ?? 31337),
			'--timestamp',
			String(options.timestamp ?? 1_700_000_000),
		];
		if (options.stateFile) {
			args.push('--state', options.stateFile);
		}
		// detached: its own process group, stopped as a group.
		this.child = spawn('anvil', args, {stdio: 'ignore', detached: true});
		const deadline = Date.now() + 10_000;
		while (Date.now() < deadline) {
			if (this.child.exitCode !== null) {
				throw new Error(`anvil exited with ${this.child.exitCode}`);
			}
			try {
				const res = await fetch(NODE_URL, {
					method: 'POST',
					headers: {'Content-Type': 'application/json'},
					body: JSON.stringify({
						jsonrpc: '2.0',
						id: 1,
						method: 'eth_chainId',
						params: [],
					}),
				});
				if (res.ok) {
					return;
				}
			} catch {
				// not listening yet
			}
			await new Promise((r) => setTimeout(r, 50));
		}
		await this.stop();
		throw new Error(`anvil did not start on ${NODE_URL}`);
	}

	async stop(): Promise<void> {
		const child = this.child;
		if (!child) {
			return;
		}
		this.child = undefined;
		if (child.exitCode !== null || child.signalCode !== null) {
			return;
		}
		const exited = new Promise<void>((resolve) =>
			child.once('exit', () => resolve()),
		);
		// SIGINT lets anvil dump its --state file.
		try {
			process.kill(-child.pid!, 'SIGINT');
		} catch {
			child.kill('SIGINT');
		}
		const timeout = setTimeout(() => {
			try {
				process.kill(-child.pid!, 'SIGKILL');
			} catch {
				child.kill('SIGKILL');
			}
		}, 5_000);
		await exited;
		clearTimeout(timeout);
	}

	async rpc<T>(method: string, params: unknown[] = []): Promise<T> {
		const res = await fetch(NODE_URL, {
			method: 'POST',
			headers: {'Content-Type': 'application/json'},
			body: JSON.stringify({jsonrpc: '2.0', id: 1, method, params}),
		});
		const json = (await res.json()) as {result: T; error?: unknown};
		if (json.error) {
			throw new Error(JSON.stringify(json.error));
		}
		return json.result;
	}
}
