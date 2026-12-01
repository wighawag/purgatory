<script lang="ts">
	import {theme} from '$lib/theme';
	import {LAYERS} from '$lib/core/ui/layers';
	import {Toaster} from '$lib/shadcn/ui/sonner';
	import {ModeWatcher} from 'mode-watcher';
	import {onMount} from 'svelte';
	import '../app.css';
	let {children} = $props();
	// After <ModeWatcher>'s own onMount (a child mounts first): see core/theme.
	onMount(theme.enforce);
</script>

<ModeWatcher {...theme.modeWatcher} />

{@render children()}

<!--
	OVERLAY LAYERS (see core/ui/layers.ts): portal targets for dialogs, and the
	toasts in their own layer.
-->
{#snippet toastLayer()}
	<Toaster richColors closeButton position="bottom-right" />
{/snippet}

{#each LAYERS as layer (layer.id)}
	<div id={layer.id} data-layer={layer.name}>
		{#if layer.name === 'toast'}{@render toastLayer()}{/if}
	</div>
{/each}
