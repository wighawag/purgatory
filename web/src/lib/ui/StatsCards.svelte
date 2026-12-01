<script lang="ts">
	import type {MempoolStats} from '$lib/purgatory/api';
	import {formatAge} from '$lib/purgatory/format';
	import * as Card from '$lib/shadcn/ui/card';

	let {stats}: {stats: MempoolStats | undefined} = $props();

	const items = $derived([
		{label: 'Pending', value: stats?.totalPending, id: 'pending'},
		{label: 'Forwarded', value: stats?.totalForwarded, id: 'forwarded'},
		{label: 'Dropped', value: stats?.totalDropped, id: 'dropped'},
		{label: 'Unique senders', value: stats?.uniqueSenders, id: 'senders'},
		{
			label: 'Oldest pending',
			value:
				stats?.oldestPendingAge === undefined
					? stats
						? '-'
						: undefined
					: formatAge(stats.oldestPendingAge),
			id: 'oldest',
		},
	]);
</script>

<section class="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-5">
	{#each items as item (item.id)}
		<Card.Root class="gap-1 py-4">
			<Card.Header class="px-4">
				<Card.Description>{item.label}</Card.Description>
				<Card.Title class="text-2xl tabular-nums" data-testid="stat-{item.id}">
					{item.value ?? '…'}
				</Card.Title>
			</Card.Header>
		</Card.Root>
	{/each}
</section>
