/**
 * Where this app is composed: the dashboard over purgatory's REST API, with
 * errors shown as toasts. Kept out of `core/` (see
 * test/framework-boundary.test.ts): a composition root may import `./kit/*`.
 */
import {toast} from 'svelte-sonner';
import {version} from './kit/environment';
import {createMempoolApi} from './purgatory/api';
import {createDashboard} from './purgatory/dashboard';
import {createClock} from './purgatory/clock';

export const dashboard = createDashboard({
	api: createMempoolApi((input, init) => fetch(input, init)),
	notifyError: (message) => toast.error(message),
	notifySuccess: (message) => toast.success(message),
});

/** unix seconds, ticking every second (for transaction ages) */
export const now = createClock();

export {version};
