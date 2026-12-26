<script lang="ts">
	// A part of a page of settings: a heading over the groups that are about
	// one thing.
	import type { Snippet } from 'svelte';

	let {
		id,
		title,
		danger = false,
		description,
		children
	}: {
		/** Names the part, for tests. */
		id: string;
		title: string;
		/** What is in it cannot be taken back by a second click. */
		danger?: boolean;
		description?: Snippet;
		/** The part's `SettingsGroup`s. */
		children: Snippet;
	} = $props();
</script>

<section class="flex min-w-0 flex-col gap-3" data-testid="settings-part-{id}">
	<header class="flex flex-col gap-0.5 border-b pb-2 {danger ? 'border-destructive/40' : ''}">
		<h2 class="text-lg leading-tight font-semibold {danger ? 'text-destructive' : ''}">{title}</h2>
		{#if description}
			<p class="text-sm text-muted-foreground">{@render description()}</p>
		{/if}
	</header>
	{@render children()}
</section>
