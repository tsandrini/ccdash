<script lang="ts">
	// A group of settings under one heading: its rows in one bordered
	// list, and where their values live said once, beside the heading.
	import type { Snippet } from 'svelte';
	import Where from './Where.svelte';

	let {
		title,
		where,
		description,
		children
	}: {
		title: string;
		/** Where the group's settings live; a row that differs says so itself. */
		where?: 'shared' | 'device' | 'file';
		/** A sentence or two under the heading. */
		description?: Snippet;
		/** The group's `SettingRow`s. */
		children: Snippet;
	} = $props();
</script>

<section class="flex min-w-0 flex-col gap-1.5" data-testid="settings-group">
	<header class="flex flex-wrap items-center gap-x-2 gap-y-1">
		<h2 class="text-base font-semibold">{title}</h2>
		{#if where}<Where {where} />{/if}
	</header>
	{#if description}
		<p class="text-sm text-muted-foreground">{@render description()}</p>
	{/if}
	<div class="divide-y rounded-lg border px-3">
		{@render children()}
	</div>
</section>
