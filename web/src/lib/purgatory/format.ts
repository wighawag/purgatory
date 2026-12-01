/**
 * Display helpers for the dashboard: wei/gwei/ether conversions (exact, with
 * bigint), short hashes, ages, and nonce conflicts among held transactions.
 */
import type {TransactionInfo} from './api';

const GWEI = 10n ** 9n;
const ETHER = 10n ** 18n;

function decimal(value: bigint, unit: bigint, decimals: number): string {
	const whole = value / unit;
	const fraction = (value % unit).toString().padStart(decimals, '0');
	const trimmed = fraction.replace(/0+$/, '');
	return trimmed ? `${whole}.${trimmed}` : `${whole}`;
}

/** hex or decimal wei to a gwei string (`'10'`, `'1.5'`) */
export function weiToGwei(wei: string): string {
	return decimal(BigInt(wei), GWEI, 9);
}

/** hex or decimal wei to an ether string */
export function weiToEther(wei: string): string {
	return decimal(BigInt(wei), ETHER, 18);
}

/**
 * A gwei amount typed by the user (`'10'`, `'0.5'`) to decimal wei, or
 * `undefined` when it is not a non-negative number with at most 9 decimals.
 */
export function gweiToWei(gwei: string): string | undefined {
	const match = /^\s*(\d*)(?:\.(\d{0,9}))?\s*$/.exec(gwei);
	if (!match || (match[1] === '' && !match[2])) return undefined;
	const whole = BigInt(match[1] || '0');
	const fraction = BigInt((match[2] ?? '').padEnd(9, '0') || '0');
	return (whole * GWEI + fraction).toString();
}

/** `0x12345678…9abcdef0` */
export function shortHex(value: string, start = 10, end = 8): string {
	return value.length <= start + end + 1
		? value
		: `${value.slice(0, start)}…${value.slice(-end)}`;
}

/** `42s`, `5m`, `3h`, `2d` */
export function formatAge(seconds: number): string {
	const s = Math.max(0, Math.floor(seconds));
	if (s < 60) return `${s}s`;
	if (s < 3600) return `${Math.floor(s / 60)}m`;
	if (s < 86400) return `${Math.floor(s / 3600)}h`;
	return `${Math.floor(s / 86400)}d`;
}

export function age(createdAt: number, nowSeconds: number): string {
	return formatAge(nowSeconds - createdAt);
}

/** `<from>:<nonce>` keys shared by more than one pending transaction */
export function nonceConflicts(transactions: TransactionInfo[]): Set<string> {
	const seen = new Map<string, number>();
	for (const tx of transactions) {
		if (tx.status !== 'pending') continue;
		const key = conflictKey(tx);
		seen.set(key, (seen.get(key) ?? 0) + 1);
	}
	return new Set([...seen].filter(([, n]) => n > 1).map(([key]) => key));
}

export function conflictKey(
	tx: Pick<TransactionInfo, 'from' | 'nonce'>,
): string {
	return `${tx.from.toLowerCase()}:${tx.nonce}`;
}
