import {describe, it, expect, beforeAll, afterAll} from 'vitest';
import {chromium, type Browser, type Page} from 'playwright';
import {parseGwei} from 'viem';
import {setupTestEnvironment, TEST_RECIPIENT} from '../fixtures/setup.js';
import {createSignedTransaction} from '../fixtures/tx.js';
import {
	DEFAULT_PURGATORY_CMD,
	startPurgatory,
	type Purgatory,
} from '../harness/purgatory.js';

// Browser smoke test of the embedded dashboard (headless Chromium through
// Playwright): every feature of the page against a live purgatory. Only for
// the Rust binary (the TypeScript CLI served the old htmx page).
const isTypeScriptCli =
	(process.env.PURGATORY_CMD || DEFAULT_PURGATORY_CMD) ===
	DEFAULT_PURGATORY_CMD;

describe.skipIf(isTypeScriptCli)('Dashboard in a browser', () => {
	let purgatory: Purgatory;
	let browser: Browser;
	let page: Page;
	let chainId: number;
	let nonce: number;

	beforeAll(async () => {
		const ctx = await setupTestEnvironment();
		chainId = ctx.chain.id;
		// high nonces: the shared test node must not mine these
		nonce = 9000;
		purgatory = await startPurgatory({rpcUrl: ctx.rpcUrl});
		browser = await chromium.launch();
		page = await browser.newPage();
	}, 60_000);

	afterAll(async () => {
		await browser?.close();
		await purgatory?.stop();
	});

	async function send(n: number, gwei = '10', value = 1n): Promise<string> {
		const raw = await createSignedTransaction({
			to: TEST_RECIPIENT,
			value,
			nonce: n,
			gasPrice: parseGwei(gwei),
			chainId,
		});
		const json = await purgatory.rpc<string>('eth_sendRawTransaction', [raw]);
		expect(json.error).toBeUndefined();
		return json.result!;
	}

	async function state() {
		const res = await purgatory.request('/api/mempool/state');
		return ((await res.json()) as any).data;
	}

	const rows = (table: string) =>
		page.locator(`[data-testid="transactions-${table}"] tbody tr`);

	it('works end to end', async () => {
		await page.goto(`${purgatory.url}/`);
		await page.waitForURL(/\/ui\/$/);
		await expect
			.poll(() => page.getByTestId('stat-pending').textContent())
			.toContain('0');
		await expect.poll(() => page.getByTestId('empty-pending').count()).toBe(1);

		// settings: hold transactions
		await page.getByTestId('toggle-auto-forward').click();
		await expect
			.poll(() => page.getByTestId('auto-forward-state').textContent())
			.toContain('Off');
		expect((await state()).autoForward).toBe(false);

		// minimum gas price, in gwei
		await page.locator('#min-gas-price').fill('2.5');
		await page.locator('#min-gas-price').press('Enter');
		await expect
			.poll(async () => (await state()).minGasPrice)
			.toBe(`0x${parseGwei('2.5').toString(16)}`);
		await page.locator('#min-gas-price').fill('0');
		await page.locator('#min-gas-price').press('Enter');
		await expect.poll(async () => (await state()).minGasPrice).toBe('0x0');

		// held transactions appear (polling), same-nonce ones are highlighted
		const a = await send(nonce);
		const b = await send(nonce, '11', 2n);
		const c = await send(nonce + 1);
		await expect.poll(() => rows('pending').count(), {timeout: 5000}).toBe(3);
		await expect
			.poll(() => page.locator('tr[data-conflict="true"]').count())
			.toBe(2);
		await expect
			.poll(() => page.getByTestId('stat-pending').textContent(), {
				timeout: 7000,
			})
			.toContain('3');

		// hide, then restore from the hidden list
		await page.locator(`tr[data-hash="${b}"]`).getByText('Hide').click();
		await expect.poll(() => rows('hidden').count()).toBe(1);
		await expect.poll(() => rows('pending').count()).toBe(2);
		await page
			.locator(`[data-testid="transactions-hidden"] tr[data-hash="${b}"]`)
			.getByText('Restore')
			.click();
		await expect.poll(() => page.getByTestId('empty-hidden').count()).toBe(1);
		await expect.poll(() => rows('pending').count()).toBe(3);

		// drop one, include another
		await page.locator(`tr[data-hash="${b}"]`).getByText('Drop').click();
		await expect.poll(() => rows('pending').count()).toBe(2);
		await page.locator(`tr[data-hash="${a}"]`).getByText('Include').click();
		await expect.poll(() => rows('pending').count()).toBe(1);
		expect((await purgatory.storage.getTransaction(a))?.status).toBe(
			'forwarded',
		);

		// an API error is shown as a toast: the row is dropped behind the
		// page's back, then included from the (stale) list
		await purgatory.storage.updateStatus(c, 'dropped', 'elsewhere');
		await page.locator(`tr[data-hash="${c}"]`).getByText('Include').click();
		await expect
			.poll(() => page.getByText('Transaction already dropped').count())
			.toBeGreaterThan(0);

		// history shows every status
		await page.getByRole('tab', {name: 'History'}).click();
		await expect.poll(() => rows('history').count()).toBe(3);
		await expect
			.poll(() =>
				page.locator('[data-testid="transactions-history"]').textContent(),
			)
			.toMatch(/forwarded[\s\S]*dropped|dropped[\s\S]*forwarded/);
		await page.getByRole('tab', {name: 'Pending'}).click();

		// replacement mode and its bump
		await page.getByText('Switch to node-like').click();
		await expect
			.poll(async () => (await state()).replacementEnabled)
			.toBe(true);
		await page.locator('#bump').fill('25');
		await page.locator('#bump').press('Enter');
		await expect.poll(async () => (await state()).minReplacementBump).toBe(25);

		// flush all (with confirmation)
		await send(nonce + 2);
		await send(nonce + 3);
		await expect.poll(() => rows('pending').count(), {timeout: 5000}).toBe(2);
		await page.getByRole('button', {name: 'Flush all'}).click();
		await page.getByRole('button', {name: 'Flush', exact: true}).click();
		await expect.poll(() => page.getByTestId('empty-pending').count()).toBe(1);

		// clear pending (with confirmation)
		await send(nonce + 4);
		await expect.poll(() => rows('pending').count(), {timeout: 5000}).toBe(1);
		await page.getByRole('button', {name: 'Clear pending'}).click();
		await page.getByRole('button', {name: 'Clear', exact: true}).click();
		await expect.poll(() => page.getByTestId('empty-pending').count()).toBe(1);
		expect(await purgatory.storage.getPendingTransactions()).toEqual([]);
	}, 60_000);
});
