<script lang="ts">
	// A part of the Now page: its name, how many there are, and the way to
	// the page that has all of it.
	import type { Snippet } from 'svelte';
	import ArrowRightIcon from '@lucide/svelte/icons/arrow-right';

	let {
		title,
		count,
		note,
		href,
		all = 'All',
		testid,
		children
	}: {
		title: string;
		count?: number;
		/** After the count, in a few words. */
		note?: string;
		href?: string;
		/** What the link to the whole of it says. */
		all?: string;
		testid?: string;
		children: Snippet;
	} = $props();
	const id = $props.id();
</script>

<section class="flex min-w-0 flex-col gap-2" aria-labelledby={id} data-testid={testid}>
	<div class="flex min-w-0 items-baseline gap-2 px-1">
		<h2 {id} class="shrink-0 text-sm font-semibold">{title}</h2>
		{#if count !== undefined}
			<span class="text-sm text-muted-foreground tabular-nums">{count}</span>
		{/if}
		{#if note}<span class="min-w-0 truncate text-xs text-muted-foreground">{note}</span>{/if}
		{#if href}
			<a
				{href}
				class="group/all ml-auto inline-flex shrink-0 items-center gap-1 text-xs text-muted-foreground hover:text-foreground pointer-coarse:py-1"
				>{all}<ArrowRightIcon
					class="size-3 transition-transform group-hover/all:translate-x-0.5"
					aria-hidden="true"
				/></a
			>
		{/if}
	</div>
	{@render children()}
</section>
