import type {Chain} from 'viem';

export async function getChain(rpcUrl: string): Promise<Chain> {
	const res = await fetch(rpcUrl, {
		method: 'POST',
		headers: {'Content-Type': 'application/json'},
		body: JSON.stringify({jsonrpc: '2.0', id: 1, method: 'eth_chainId'}),
	});
	const json = (await res.json()) as {result?: string};
	if (!res.ok || !json.result) {
		throw new Error('Failed to get chain ID');
	}

	return {
		id: Number(json.result),
		name: 'Unknown',
		nativeCurrency: {
			decimals: 18,
			name: 'Ether',
			symbol: 'ETH',
		},
		rpcUrls: {
			default: {
				http: [rpcUrl],
			},
		},
	};
}
