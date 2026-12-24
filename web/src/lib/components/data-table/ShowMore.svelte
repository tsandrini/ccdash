<script lang="ts">
	// The end of a list that grows downwards: its next rows on a button,
	// with how many there still are. Nothing once every row is there.
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import { Button } from '#lib/components/ui/button/index.js';

	let {
		left,
		busy,
		label = 'Show more',
		onclick
	}: {
		/** Rows not read yet. */
		left: number;
		busy: boolean;
		label?: string;
		onclick: () => void;
	} = $props();
</script>

{#if left > 0}
	<Button
		variant="outline"
		size="sm"
		class="self-center"
		disabled={busy}
		{onclick}
		data-testid="show-more"
	>
		{#if busy}<LoaderCircleIcon class="animate-spin" />{/if}
		{label} ({left} left)
	</Button>
{/if}
