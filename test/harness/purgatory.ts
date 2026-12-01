import {spawn, type ChildProcess} from 'node:child_process';
import {mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {createServer} from 'node:net';
import {tmpdir} from 'node:os';
import {isAbsolute, join, resolve} from 'node:path';
import {TestStorage} from './storage.js';
import {PID_DIR_ENV} from './no-leftovers.js';

function pidFile(child: ChildProcess): string | undefined {
	const dir = process.env[PID_DIR_ENV];
	return dir && child.pid ? join(dir, String(child.pid)) : undefined;
}

// The repo root: relative paths in PURGATORY_CMD are resolved against it.
export const REPO_ROOT = resolve(import.meta.dirname, '../..');

// The command that starts the purgatory under test. The harness appends
// --port, --db, --rpc-url and the per-test args itself.
export const DEFAULT_PURGATORY_CMD = 'node platforms/nodejs/dist/cli.js';

export function purgatoryCommand(): string[] {
	const cmd = (process.env.PURGATORY_CMD || DEFAULT_PURGATORY_CMD).trim();
	return cmd.split(/\s+/).map((token) => {
		if (!token.startsWith('-') && token.includes('/') && !isAbsolute(token)) {
			return join(REPO_ROOT, token);
		}
		return token;
	});
}

export type StartOptions = {
	rpcUrl: string;
	// The db file. Default: `purgatory.db` in a temp dir made (and removed)
	// by the harness. When given, the caller owns its directory.
	db?: string;
	// Extra CLI args (e.g. ['--chain-recheck-interval-ms', '100']).
	args?: string[];
	// Extra environment variables for the process.
	env?: Record<string, string>;
};

export type Purgatory = {
	url: string;
	port: number;
	db: string;
	// Every stdout and stderr line printed so far.
	output: string[];
	storage: TestStorage;
	rpc<T = unknown>(
		method: string,
		params?: unknown[],
		id?: number | string | null,
	): Promise<{
		jsonrpc?: string;
		id?: unknown;
		result?: T;
		error?: {code: number; message: string; data?: unknown};
	}>;
	request(path: string, init?: RequestInit): Promise<Response>;
	stop(): Promise<void>;
};

const running = new Set<ChildProcess>();

function killGroup(child: ChildProcess, signal: NodeJS.Signals) {
	try {
		process.kill(-child.pid!, signal);
	} catch {
		try {
			child.kill(signal);
		} catch {
			// already gone
		}
	}
}

// Backstop: never leave a purgatory behind, even when a test crashes the
// worker before its afterEach runs.
process.once('exit', () => {
	for (const child of running) killGroup(child, 'SIGKILL');
});

export async function freePort(): Promise<number> {
	return new Promise((resolvePort, reject) => {
		const server = createServer();
		server.unref();
		server.on('error', reject);
		server.listen(0, () => {
			const address = server.address();
			const port = typeof address === 'object' && address ? address.port : 0;
			server.close(() => resolvePort(port));
		});
	});
}

export async function startPurgatory(
	options: StartOptions,
): Promise<Purgatory> {
	const ownDir = options.db
		? undefined
		: mkdtempSync(join(tmpdir(), 'purgatory-acceptance-'));
	const db = options.db ?? join(ownDir!, 'purgatory.db');
	const port = await freePort();
	const [command, ...baseArgs] = purgatoryCommand();
	const args = [
		...baseArgs,
		'--port',
		String(port),
		'--db',
		db,
		'--rpc-url',
		options.rpcUrl,
		...(options.args ?? []),
	];

	const env: Record<string, string | undefined> = {...process.env};
	// The test decides the upstream and the db, not the developer's shell.
	delete env.RPC_URL;
	delete env.DB;
	Object.assign(env, options.env);

	// cwd: a temp dir, so no .env of the repo is picked up. detached: its own
	// process group, stopped as a group.
	const cwd = ownDir ?? tmpdir();
	const child = spawn(command, args, {
		cwd,
		env,
		stdio: ['ignore', 'pipe', 'pipe'],
		detached: true,
	});
	running.add(child);
	const recorded = pidFile(child);
	if (recorded) writeFileSync(recorded, ownDir ?? '');

	const output: string[] = [];
	for (const stream of [child.stdout!, child.stderr!]) {
		let buffer = '';
		stream.setEncoding('utf8');
		stream.on('data', (chunk: string) => {
			buffer += chunk;
			const lines = buffer.split('\n');
			buffer = lines.pop()!;
			output.push(...lines);
		});
		stream.on('end', () => {
			if (buffer) output.push(buffer);
			buffer = '';
		});
	}
	const exited = new Promise<void>((r) => child.once('exit', () => r()));

	const url = `http://127.0.0.1:${port}`;
	let storage: TestStorage | undefined;

	const stop = async () => {
		storage?.close();
		storage = undefined;
		if (running.has(child)) {
			running.delete(child);
			if (child.exitCode === null && child.signalCode === null) {
				killGroup(child, 'SIGTERM');
				const timeout = setTimeout(() => killGroup(child, 'SIGKILL'), 5_000);
				await exited;
				clearTimeout(timeout);
			}
			if (recorded) rmSync(recorded, {force: true});
		}
		if (ownDir) rmSync(ownDir, {recursive: true, force: true});
	};

	const deadline = Date.now() + 20_000;
	for (;;) {
		if (child.exitCode !== null || child.signalCode !== null) {
			await stop();
			throw new Error(
				`purgatory exited (${child.exitCode ?? child.signalCode}) before answering /health:\n${output.join('\n')}`,
			);
		}
		try {
			const res = await fetch(`${url}/health`);
			if (res.ok) break;
		} catch {
			// not listening yet
		}
		if (Date.now() > deadline) {
			await stop();
			throw new Error(
				`purgatory did not answer /health on ${url}:\n${output.join('\n')}`,
			);
		}
		await new Promise((r) => setTimeout(r, 50));
	}

	storage = new TestStorage(db);

	return {
		url,
		port,
		db,
		output,
		get storage() {
			if (!storage) throw new Error('purgatory stopped');
			return storage;
		},
		async rpc(method, params = [], id = 1) {
			const res = await fetch(`${url}/rpc`, {
				method: 'POST',
				headers: {'Content-Type': 'application/json'},
				body: JSON.stringify({jsonrpc: '2.0', id, method, params}),
			});
			return res.json() as any;
		},
		request(path, init) {
			return fetch(`${url}${path}`, init);
		},
		stop,
	};
}
