import {readable, type Readable} from 'svelte/store';

/** Unix seconds, updated every second while subscribed. */
export function createClock(
	nowMs: () => number = () => Date.now(),
): Readable<number> {
	return readable(Math.floor(nowMs() / 1000), (set) => {
		const id = setInterval(() => set(Math.floor(nowMs() / 1000)), 1000);
		return () => clearInterval(id);
	});
}
