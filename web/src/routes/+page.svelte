<script lang="ts">
	import {dashboard, now} from '$lib';
	import StatsCards from '$lib/ui/StatsCards.svelte';
	import SettingsPanel from '$lib/ui/SettingsPanel.svelte';
	import TransactionTable from '$lib/ui/TransactionTable.svelte';
	import ConfirmButton from '$lib/ui/ConfirmButton.svelte';
	import * as Tabs from '$lib/shadcn/ui/tabs';
	import * as Card from '$lib/shadcn/ui/card';
	import {onMount} from 'svelte';

	const {
		stats,
		settings,
		transactions,
		hidden,
		conflicts,
		view,
		busy,
		connectionError,
	} = dashboard;

	onMount(() => dashboard.start());
</script>

<svelte:head><title>purgatory</title></svelte:head>

<main class="mx-auto flex max-w-7xl flex-col gap-6 p-4 sm:p-6">
	<header class="flex flex-wrap items-center justify-between gap-4">
		<div>
			<h1 class="text-2xl font-semibold tracking-tight">purgatory</h1>
			<p class="text-sm text-muted-foreground">
				Local mempool: hold, inspect, include or drop transactions before they
				reach the node.
			</p>
		</div>
		<div class="flex gap-2">
			<ConfirmButton
				label="Flush all"
				title="Forward all pending transactions?"
				description="Every pending transaction is sent to the node, sender by sender in nonce order."
				confirmLabel="Flush"
				onConfirm={dashboard.flush}
			/>
			<ConfirmButton
				label="Clear pending"
				title="Clear all pending transactions?"
				description="Pending transactions are deleted (hidden ones included). The history is kept."
				confirmLabel="Clear"
				variant="destructive"
				onConfirm={dashboard.clear}
			/>
		</div>
	</header>

	{#if $connectionError}
		<div
			class="rounded-md border border-destructive/50 px-4 py-2 text-sm text-destructive"
			data-testid="connection-error"
		>
			{$connectionError}
		</div>
	{/if}

	<StatsCards stats={$stats} />

	<SettingsPanel settings={$settings} {dashboard} />

	<Card.Root>
		<Card.Content>
			<Tabs.Root
				value={$view}
				onValueChange={(v) => dashboard.setView(v as 'pending' | 'history')}
			>
				<Tabs.List>
					<Tabs.Trigger value="pending">Pending</Tabs.Trigger>
					<Tabs.Trigger value="history">History</Tabs.Trigger>
				</Tabs.List>
			</Tabs.Root>
			<div class="mt-4">
				<TransactionTable
					transactions={$transactions}
					conflicts={$conflicts}
					busy={$busy}
					now={$now}
					mode={$view}
					{dashboard}
				/>
			</div>
		</Card.Content>
	</Card.Root>

	<Card.Root>
		<Card.Header>
			<Card.Title>Hidden transactions</Card.Title>
			<Card.Description>
				Hidden from the lists (and from wallets asking for pending
				transactions), kept in the db, restorable.
			</Card.Description>
		</Card.Header>
		<Card.Content>
			<TransactionTable
				transactions={$hidden}
				conflicts={new Set()}
				busy={$busy}
				now={$now}
				mode="hidden"
				{dashboard}
			/>
		</Card.Content>
	</Card.Root>
</main>
