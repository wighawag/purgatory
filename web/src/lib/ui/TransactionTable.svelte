<script lang="ts">
	import type {TransactionInfo} from '$lib/purgatory/api';
	import type {Dashboard} from '$lib/purgatory/dashboard';
	import {
		age,
		conflictKey,
		shortHex,
		weiToEther,
		weiToGwei,
	} from '$lib/purgatory/format';
	import {Button} from '$lib/shadcn/ui/button';
	import {Badge} from '$lib/shadcn/ui/badge';

	let {
		transactions,
		conflicts,
		busy,
		now,
		mode,
		dashboard,
	}: {
		transactions: TransactionInfo[];
		conflicts: Set<string>;
		busy: Set<string>;
		now: number;
		mode: 'pending' | 'history' | 'hidden';
		dashboard: Dashboard;
	} = $props();

	const statusVariant = (status: string) =>
		status === 'pending'
			? 'default'
			: status === 'forwarded'
				? 'secondary'
				: 'destructive';
</script>

{#if transactions.length === 0}
	<p
		class="py-8 text-center text-sm text-muted-foreground"
		data-testid="empty-{mode}"
	>
		{mode === 'pending'
			? 'No pending transactions'
			: mode === 'hidden'
				? 'No hidden transactions'
				: 'No transactions yet'}
	</p>
{:else}
	<div class="overflow-x-auto">
		<table class="w-full text-sm" data-testid="transactions-{mode}">
			<thead class="text-left text-muted-foreground">
				<tr class="border-b">
					<th class="p-2 font-medium">Hash</th>
					<th class="p-2 font-medium">From</th>
					<th class="p-2 font-medium">To</th>
					<th class="p-2 font-medium">Value (ETH)</th>
					<th class="p-2 font-medium">Gas price (gwei)</th>
					<th class="p-2 font-medium">Nonce</th>
					<th class="p-2 font-medium">Age</th>
					<th class="p-2 font-medium">Status</th>
					<th class="p-2 text-right font-medium">Actions</th>
				</tr>
			</thead>
			<tbody>
				{#each transactions as tx (tx.hash)}
					{@const conflict = conflicts.has(conflictKey(tx))}
					<tr
						class="border-b last:border-0 {conflict ? 'bg-amber-500/10' : ''}"
						data-hash={tx.hash}
						data-conflict={conflict}
					>
						<td class="p-2 font-mono" title={tx.hash}>{shortHex(tx.hash)}</td>
						<td class="p-2 font-mono" title={tx.from}>
							{shortHex(tx.from, 8, 6)}
						</td>
						<td class="p-2 font-mono" title={tx.to ?? 'contract creation'}>
							{tx.to ? shortHex(tx.to, 8, 6) : 'create'}
						</td>
						<td class="p-2 tabular-nums">{weiToEther(tx.value)}</td>
						<td class="p-2 tabular-nums">{weiToGwei(tx.gasPrice)}</td>
						<td class="p-2 tabular-nums">
							{tx.nonce}
							{#if conflict}
								<Badge
									variant="outline"
									class="ml-1 border-amber-500 text-amber-500"
									title="Several pending transactions share this nonce"
								>
									conflict
								</Badge>
							{/if}
						</td>
						<td class="p-2 tabular-nums">{age(tx.createdAt, now)}</td>
						<td class="p-2">
							<Badge variant={statusVariant(tx.status)} title={tx.dropReason}>
								{tx.status}
							</Badge>
						</td>
						<td class="p-2">
							<div class="flex justify-end gap-1">
								{#if mode === 'hidden'}
									<Button
										size="sm"
										variant="outline"
										disabled={busy.has(tx.hash)}
										onclick={() => dashboard.restore(tx.hash)}
									>
										Restore
									</Button>
								{:else}
									{#if tx.status === 'pending'}
										<Button
											size="sm"
											disabled={busy.has(tx.hash)}
											onclick={() => dashboard.include(tx.hash)}
										>
											Include
										</Button>
										<Button
											size="sm"
											variant="destructive"
											disabled={busy.has(tx.hash)}
											onclick={() => dashboard.drop(tx.hash)}
										>
											Drop
										</Button>
									{/if}
									<Button
										size="sm"
										variant="ghost"
										disabled={busy.has(tx.hash)}
										onclick={() => dashboard.hide(tx.hash)}
									>
										Hide
									</Button>
								{/if}
							</div>
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
{/if}
