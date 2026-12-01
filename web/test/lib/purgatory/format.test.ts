import {describe, it, expect} from 'vitest';
import {
	weiToGwei,
	weiToEther,
	gweiToWei,
	shortHex,
	formatAge,
	nonceConflicts,
} from '../../../src/lib/purgatory/format';
import type {TransactionInfo} from '../../../src/lib/purgatory/api';

const tx = (
	from: string,
	nonce: number,
	status = 'pending',
): TransactionInfo => ({
	hash: `0x${from}${nonce}${status}`,
	from,
	to: null,
	nonce,
	gasPrice: '0x0',
	gasLimit: '0x5208',
	value: '0x0',
	data: null,
	status,
	createdAt: 0,
});

describe('units', () => {
	it('converts wei to gwei and ether exactly', () => {
		expect(weiToGwei('0x2540be400')).toBe('10');
		expect(weiToGwei('1500000000')).toBe('1.5');
		expect(weiToGwei('0x0')).toBe('0');
		expect(weiToGwei('1')).toBe('0.000000001');
		expect(weiToEther('0xde0b6b3a7640000')).toBe('1');
		expect(weiToEther('0x38d7ea4c68000')).toBe('0.001');
	});

	it('parses gwei typed by a user', () => {
		expect(gweiToWei('10')).toBe('10000000000');
		expect(gweiToWei(' 0.5 ')).toBe('500000000');
		expect(gweiToWei('.25')).toBe('250000000');
		expect(gweiToWei('0')).toBe('0');
		expect(gweiToWei('1.000000001')).toBe('1000000001');
		expect(gweiToWei('1.0000000001')).toBeUndefined();
		expect(gweiToWei('-1')).toBeUndefined();
		expect(gweiToWei('abc')).toBeUndefined();
		expect(gweiToWei('')).toBeUndefined();
		expect(gweiToWei('.')).toBeUndefined();
	});
});

describe('display', () => {
	it('shortens hashes', () => {
		expect(shortHex('0x' + 'a'.repeat(64))).toBe('0xaaaaaaaa…aaaaaaaa');
		expect(shortHex('0x1234')).toBe('0x1234');
	});

	it('formats ages', () => {
		expect(formatAge(5)).toBe('5s');
		expect(formatAge(125)).toBe('2m');
		expect(formatAge(7200)).toBe('2h');
		expect(formatAge(200000)).toBe('2d');
		expect(formatAge(-3)).toBe('0s');
	});
});

describe('nonce conflicts', () => {
	it('flags pending transactions sharing a sender and nonce', () => {
		const conflicts = nonceConflicts([
			tx('0xA', 0),
			tx('0xa', 0),
			tx('0xa', 1),
			tx('0xb', 0),
		]);
		expect([...conflicts]).toEqual(['0xa:0']);
	});

	it('ignores transactions that are not pending', () => {
		expect(nonceConflicts([tx('0xa', 0), tx('0xa', 0, 'forwarded')]).size).toBe(
			0,
		);
	});
});
