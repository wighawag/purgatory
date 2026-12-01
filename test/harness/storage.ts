import {DatabaseSync} from 'node:sqlite';

// Test-side access to the SAME SQLite file a purgatory process uses, so a
// test can seed settings and assert on what the server stored. Plain SQL
// against the schema purgatory creates; it mirrors the queries of the
// TypeScript `MempoolStorage` the in-process tests used.

export type TransactionStatus =
	| 'pending'
	| 'forwarded'
	| 'dropped'
	| 'replaced';

export type StoredTransaction = {
	hash: string;
	rawTx: string;
	from: string;
	to: string | null;
	nonce: number;
	gasPrice?: bigint;
	maxFeePerGas?: bigint;
	maxPriorityFeePerGas?: bigint;
	gasLimit: bigint;
	value: bigint;
	data: string | null;
	chainId?: number;
	txType: string;
	status: TransactionStatus;
	createdAt: number;
	forwardedAt?: number;
	droppedAt?: number;
	dropReason?: string;
	deletedAt?: number;
};

export type TransactionFilter = {
	status?: TransactionStatus;
	from?: string;
	limit?: number;
	offset?: number;
	includeHidden?: boolean;
};

type Row = Record<string, any>;

function rowToTransaction(row: Row): StoredTransaction {
	return {
		hash: row.hash,
		rawTx: row.raw_tx,
		from: row.from_address,
		to: row.to_address,
		nonce: Number(row.nonce),
		gasPrice: row.gas_price ? BigInt(row.gas_price) : undefined,
		maxFeePerGas: row.max_fee_per_gas ? BigInt(row.max_fee_per_gas) : undefined,
		maxPriorityFeePerGas: row.max_priority_fee_per_gas
			? BigInt(row.max_priority_fee_per_gas)
			: undefined,
		gasLimit: BigInt(row.gas_limit),
		value: BigInt(row.value),
		data: row.data,
		chainId: row.chain_id ?? undefined,
		txType: row.tx_type,
		status: row.status,
		createdAt: row.created_at,
		forwardedAt: row.forwarded_at ?? undefined,
		droppedAt: row.dropped_at ?? undefined,
		dropReason: row.drop_reason ?? undefined,
		deletedAt: row.deleted_at ?? undefined,
	};
}

const now = () => Math.floor(Date.now() / 1000);

export class TestStorage {
	private db: DatabaseSync;

	constructor(path: string) {
		this.db = new DatabaseSync(path, {timeout: 5_000});
		this.db.exec('PRAGMA busy_timeout = 5000');
	}

	close() {
		if (this.db.isOpen) this.db.close();
	}

	private all(sql: string, ...params: any[]): Row[] {
		return this.db.prepare(sql).all(...params) as Row[];
	}

	private run(sql: string, ...params: any[]) {
		this.db.prepare(sql).run(...params);
	}

	// === transactions ===

	async getTransaction(
		hash: string,
		includeHidden = false,
	): Promise<StoredTransaction | null> {
		let sql = 'SELECT * FROM PendingTransactions WHERE hash = ?';
		if (!includeHidden) sql += ' AND deleted_at IS NULL';
		const rows = this.all(sql, hash);
		return rows.length > 0 ? rowToTransaction(rows[0]) : null;
	}

	async getPendingTransactions(
		filter?: TransactionFilter,
	): Promise<StoredTransaction[]> {
		return this.query(filter, true);
	}

	async getTransactionHistory(
		filter?: TransactionFilter,
	): Promise<StoredTransaction[]> {
		return this.query(filter, false);
	}

	private query(
		filter: TransactionFilter | undefined,
		defaultToPending: boolean,
	): StoredTransaction[] {
		let sql = 'SELECT * FROM PendingTransactions WHERE 1=1';
		const params: any[] = [];
		if (filter?.status) {
			sql += ' AND status = ?';
			params.push(filter.status);
		} else if (defaultToPending) {
			sql += " AND status = 'pending'";
		}
		if (filter?.includeHidden !== true) sql += ' AND deleted_at IS NULL';
		if (filter?.from) {
			sql += ' AND from_address = ?';
			params.push(filter.from.toLowerCase());
		}
		sql += ' ORDER BY created_at ASC';
		if (filter?.limit) {
			sql += ' LIMIT ?';
			params.push(filter.limit);
		} else if (filter?.offset) {
			sql += ' LIMIT -1';
		}
		if (filter?.offset) {
			sql += ' OFFSET ?';
			params.push(filter.offset);
		}
		return this.all(sql, ...params).map(rowToTransaction);
	}

	async updateStatus(
		hash: string,
		status: TransactionStatus,
		reason?: string,
	): Promise<void> {
		if (status === 'forwarded') {
			this.run(
				'UPDATE PendingTransactions SET status = ?, forwarded_at = ? WHERE hash = ?',
				status,
				now(),
				hash,
			);
		} else if (status === 'dropped' || status === 'replaced') {
			this.run(
				'UPDATE PendingTransactions SET status = ?, dropped_at = ?, drop_reason = ? WHERE hash = ?',
				status,
				now(),
				reason ?? null,
				hash,
			);
		} else {
			this.run(
				'UPDATE PendingTransactions SET status = ? WHERE hash = ?',
				status,
				hash,
			);
		}
	}

	// Seed a held transaction row directly (no intake involved).
	async insertTransaction(row: {
		hash: string;
		from: string;
		nonce: number;
		chainId?: number;
		status?: TransactionStatus;
	}): Promise<void> {
		this.run(
			`INSERT INTO PendingTransactions (hash, raw_tx, from_address, to_address, nonce, gas_price, gas_limit, value, data, chain_id, tx_type, status, created_at)
			 VALUES (?, '0x00', ?, NULL, ?, '1', '21000', '0', NULL, ?, 'legacy', ?, ?)`,
			row.hash,
			row.from.toLowerCase(),
			row.nonce,
			row.chainId ?? null,
			row.status ?? 'pending',
			now(),
		);
	}

	// === state ===

	async getState(key: string): Promise<string | null> {
		const rows = this.all('SELECT value FROM MempoolState WHERE key = ?', key);
		return rows[0]?.value ?? null;
	}

	async setState(key: string, value: string): Promise<void> {
		this.run(
			'INSERT OR REPLACE INTO MempoolState (key, value, updated_at) VALUES (?, ?, ?)',
			key,
			value,
			now(),
		);
	}

	async getMinGasPrice(): Promise<bigint> {
		return BigInt((await this.getState('min_gas_price')) ?? '0');
	}

	async setMinGasPrice(price: bigint): Promise<void> {
		await this.setState('min_gas_price', price.toString());
	}

	async isAutoForward(): Promise<boolean> {
		return (await this.getState('auto_forward')) !== 'false';
	}

	async setAutoForward(enabled: boolean): Promise<void> {
		await this.setState('auto_forward', enabled.toString());
	}

	async isReplacementEnabled(): Promise<boolean> {
		return (await this.getState('replacement_enabled')) === 'true';
	}

	async setReplacementEnabled(enabled: boolean): Promise<void> {
		await this.setState('replacement_enabled', enabled.toString());
	}

	async getMinReplacementBump(): Promise<number> {
		return parseInt((await this.getState('min_replacement_bump')) ?? '10', 10);
	}

	async setMinReplacementBump(percent: number): Promise<void> {
		await this.setState('min_replacement_bump', percent.toString());
	}
}

export const CHAIN_IDENTITY_KEY = 'chain_identity';
