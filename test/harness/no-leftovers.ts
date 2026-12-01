import {mkdtempSync, readFileSync, readdirSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

// Backstop for processes a test worker could not stop itself (a worker that
// crashed or was killed mid-test): every purgatory the harness starts records
// its process group (and its temp db dir) here, and removes it when stopped. At the end of the run
// whatever is still recorded is killed.

export const PID_DIR_ENV = 'PURGATORY_ACCEPTANCE_PID_DIR';

export default function setup() {
	const dir = mkdtempSync(join(tmpdir(), 'purgatory-acceptance-pids-'));
	process.env[PID_DIR_ENV] = dir;
	return () => {
		const leftovers = readdirSync(dir).filter((name) => Number(name) > 0);
		for (const pgid of leftovers) {
			try {
				process.kill(-Number(pgid), 'SIGKILL');
			} catch {
				// already gone
			}
			// the temp dir holding its db, when the harness made one
			const dbDir = readFileSync(join(dir, pgid), 'utf8');
			if (dbDir) rmSync(dbDir, {recursive: true, force: true});
		}
		rmSync(dir, {recursive: true, force: true});
		if (leftovers.length > 0) {
			console.warn(
				`killed ${leftovers.length} purgatory process group(s) left running by a test worker`,
			);
		}
	};
}
