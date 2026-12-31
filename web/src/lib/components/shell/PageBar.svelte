<script lang="ts">
	// The bar's inside on every page but a session's: the parts the page has
	// put there (`lib/topbar.svelte.ts`). What does not fit beside the name
	// goes on a line of its own.
	import RangePicker from '#lib/components/app/RangePicker.svelte';
	import { topbar } from '#lib/topbar.svelte.js';
	import { rangeState } from '#lib/range.svelte.js';

	let { title }: { title: string } = $props();
	/** Its name alone with what can be done: the name has the room. */
	const lone = $derived(!topbar.in('views').length && !topbar.in('find').length);
	const has = $derived(
		(['find', 'main'] as const).some((p) => topbar.in(p).length) || rangeState.applies
	);
</script>

<div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-4 gap-y-1.5" data-testid="page-bar">
	<div class="flex min-h-8 min-w-0 items-center {lone ? 'flex-1 basis-56' : ''}">
		{#each topbar.in('head') as part (part)}{@render part()}
		{:else}<h1 class="truncate text-sm font-semibold">{title}</h1>{/each}
	</div>
	{#each topbar.in('views') as part (part)}{@render part()}{/each}
	{#if has}
		<div class="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2 {lone ? '' : 'grow'}">
			{#each topbar.in('find') as part (part)}{@render part()}{/each}
			<RangePicker />
			{#each topbar.in('main') as part (part)}{@render part()}{/each}
		</div>
	{/if}
</div>
