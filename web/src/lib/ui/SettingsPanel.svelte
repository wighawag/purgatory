<script lang="ts">
	import type {MempoolSettings} from '$lib/purgatory/api';
	import type {Dashboard} from '$lib/purgatory/dashboard';
	import {weiToGwei} from '$lib/purgatory/format';
	import {Button} from '$lib/shadcn/ui/button';
	import {Input} from '$lib/shadcn/ui/input';
	import {Label} from '$lib/shadcn/ui/label';
	import {Badge} from '$lib/shadcn/ui/badge';
	import * as Card from '$lib/shadcn/ui/card';

	let {
		settings,
		dashboard,
	}: {settings: MempoolSettings | undefined; dashboard: Dashboard} = $props();

	// what the user is typing (empty: show the current value as placeholder)
	let gasPriceGwei = $state('');
	let bump = $state('');
</script>

<Card.Root>
	<Card.Header>
		<Card.Title>Mempool settings</Card.Title>
	</Card.Header>
	<Card.Content class="grid gap-6 sm:grid-cols-2 lg:grid-cols-3">
		<div class="flex flex-col gap-2">
			<span class="text-sm font-medium">Auto-forward</span>
			<div class="flex items-center gap-3">
				{#if settings}
					<Badge
						variant={settings.autoForward ? 'default' : 'secondary'}
						data-testid="auto-forward-state"
					>
						{settings.autoForward ? 'On' : 'Off: holding'}
					</Badge>
					<Button
						size="sm"
						variant="outline"
						data-testid="toggle-auto-forward"
						onclick={() => dashboard.setAutoForward(!settings.autoForward)}
					>
						{settings.autoForward ? 'Hold transactions' : 'Forward on arrival'}
					</Button>
				{/if}
			</div>
		</div>

		<form
			class="flex flex-col gap-2"
			onsubmit={(e) => {
				e.preventDefault();
				dashboard.setMinGasPriceGwei(gasPriceGwei);
				gasPriceGwei = '';
			}}
		>
			<Label for="min-gas-price">Minimum gas price (gwei)</Label>
			<div class="flex gap-2">
				<Input
					id="min-gas-price"
					inputmode="decimal"
					bind:value={gasPriceGwei}
					placeholder={settings ? weiToGwei(settings.minGasPrice) : ''}
				/>
				<Button type="submit" size="sm" variant="outline">Set</Button>
			</div>
		</form>

		<div class="flex flex-col gap-2">
			<span class="text-sm font-medium">Replacement</span>
			<div class="flex flex-wrap items-center gap-3">
				{#if settings}
					<Badge
						variant={settings.replacementEnabled ? 'default' : 'secondary'}
					>
						{settings.replacementEnabled
							? 'Node-like'
							: 'Debug: same nonces allowed'}
					</Badge>
					<Button
						size="sm"
						variant="outline"
						onclick={() =>
							dashboard.setReplacementMode(!settings.replacementEnabled)}
					>
						{settings.replacementEnabled
							? 'Switch to debug'
							: 'Switch to node-like'}
					</Button>
				{/if}
			</div>
			{#if settings?.replacementEnabled}
				<form
					class="flex items-center gap-2"
					onsubmit={(e) => {
						e.preventDefault();
						dashboard.setReplacementBump(Number(bump));
						bump = '';
					}}
				>
					<Label for="bump" class="whitespace-nowrap">Min bump %</Label>
					<Input
						id="bump"
						class="w-24"
						inputmode="decimal"
						bind:value={bump}
						placeholder={String(settings.minReplacementBump)}
					/>
					<Button type="submit" size="sm" variant="outline">Set</Button>
				</form>
			{/if}
		</div>
	</Card.Content>
</Card.Root>
