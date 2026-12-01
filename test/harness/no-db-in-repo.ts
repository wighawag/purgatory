import {readdirSync} from 'node:fs';
import {join, relative} from 'node:path';
import {REPO_ROOT} from './purgatory.js';

// Every db the suite makes lives in a temp dir. This global setup fails the
// run if a `*.db` file (or its -wal/-shm/-journal companions) appeared in the
// repo tree while the suite ran.

const SKIP = new Set(['node_modules', '.git', 'target']);

function dbFiles(dir: string, found: string[] = []): string[] {
	for (const entry of readdirSync(dir, {withFileTypes: true})) {
		if (SKIP.has(entry.name)) continue;
		const path = join(dir, entry.name);
		if (entry.isDirectory()) {
			dbFiles(path, found);
		} else if (/\.db(-wal|-shm|-journal)?$/.test(entry.name)) {
			found.push(relative(REPO_ROOT, path));
		}
	}
	return found;
}

export default function setup() {
	const before = new Set(dbFiles(REPO_ROOT));
	return () => {
		const appeared = dbFiles(REPO_ROOT).filter((f) => !before.has(f));
		if (appeared.length > 0) {
			throw new Error(
				`db files appeared in the repo during the acceptance run: ${appeared.join(', ')}`,
			);
		}
	};
}
