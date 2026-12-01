#!/usr/bin/env node
'use strict';
// The `purgatory` command of the npm package: find the native binary that
// npm installed for this platform (an optional dependency such as
// `purgatory-linux-x64`) and run it.
//
// On Linux and macOS the binary REPLACES this Node process (`process.execve`,
// Node >= 22.15 / 23.11): nothing of Node stays in memory and signals go
// straight to purgatory. Elsewhere (Windows, older Node) it runs as a child
// process, with signals forwarded and its exit status passed on.

const path = require('node:path');

const PACKAGES = {
	'linux x64': 'purgatory-linux-x64',
	'linux arm64': 'purgatory-linux-arm64',
	'darwin x64': 'purgatory-darwin-x64',
	'darwin arm64': 'purgatory-darwin-arm64',
	'win32 x64': 'purgatory-win32-x64',
};

function fail(message) {
	console.error(`purgatory: ${message}`);
	process.exit(1);
}

function binaryPath() {
	if (process.env.PURGATORY_BINARY) return process.env.PURGATORY_BINARY;
	const key = `${process.platform} ${process.arch}`;
	const pkg = PACKAGES[key];
	if (!pkg) {
		fail(
			`no prebuilt binary for ${key}. Download one from https://github.com/wighawag/purgatory/releases or build it with cargo.`,
		);
	}
	let dir;
	try {
		dir = path.dirname(require.resolve(`${pkg}/package.json`));
	} catch {
		fail(
			`the package ${pkg} (the binary for ${key}) is not installed. Reinstall purgatory without --omit=optional / --no-optional.`,
		);
	}
	return path.join(
		dir,
		'bin',
		process.platform === 'win32' ? 'purgatory.exe' : 'purgatory',
	);
}

const binary = binaryPath();
const args = process.argv.slice(2);

if (process.platform !== 'win32' && typeof process.execve === 'function') {
	process.execve(binary, [binary, ...args], process.env);
}

const {spawn} = require('node:child_process');
const child = spawn(binary, args, {stdio: 'inherit'});
const forwarded = ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGBREAK'];
for (const signal of forwarded) {
	try {
		process.on(signal, () => child.kill(signal));
	} catch {
		// not a signal on this platform
	}
}
child.on('error', (error) => fail(error.message));
child.on('exit', (code, signal) => {
	if (signal) {
		for (const s of forwarded) process.removeAllListeners(s);
		process.kill(process.pid, signal);
	} else {
		process.exit(code ?? 1);
	}
});
