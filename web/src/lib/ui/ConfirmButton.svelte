<script lang="ts">
	import {Button} from '$lib/shadcn/ui/button';
	import * as Dialog from '$lib/shadcn/ui/dialog';

	let {
		label,
		title,
		description,
		confirmLabel,
		variant = 'outline',
		onConfirm,
	}: {
		label: string;
		title: string;
		description: string;
		confirmLabel: string;
		variant?: 'outline' | 'destructive' | 'default';
		onConfirm: () => unknown;
	} = $props();

	let open = $state(false);
</script>

<Dialog.Root bind:open>
	<Dialog.Trigger>
		{#snippet child({props})}
			<Button {...props} {variant}>{label}</Button>
		{/snippet}
	</Dialog.Trigger>
	<Dialog.Content>
		<Dialog.Header>
			<Dialog.Title>{title}</Dialog.Title>
			<Dialog.Description>{description}</Dialog.Description>
		</Dialog.Header>
		<Dialog.Footer>
			<Button variant="outline" onclick={() => (open = false)}>Cancel</Button>
			<Button
				{variant}
				onclick={() => {
					open = false;
					onConfirm();
				}}
			>
				{confirmLabel}
			</Button>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
