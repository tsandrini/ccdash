<script lang="ts">
	// The page of a workspace the hub does not list: an archived one, to be
	// restored, or none.
	import { Button } from '#lib/components/ui/button/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { removedOn } from '#lib/project-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let { ws }: { ws: string } = $props();

	const card = $derived(workspaces.get(ws));
</script>

<div
	class="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-lg border bg-card p-3 text-sm"
	role="status"
	data-testid="not-a-workspace"
>
	{#if card?.archived_at}
		<p class="min-w-0 flex-1">
			<strong class="font-semibold">{card.name}</strong> was archived on
			{removedOn(card.archived_at, live.now)}. Everything in it is kept.
		</p>
		<Button size="sm" {...workspaces.off} onclick={() => workspaces.ask('restore', ws)}
			>Restore…</Button
		>
	{:else}
		<p class="min-w-0 flex-1">
			ccdash has no workspace <strong class="font-semibold">{ws}</strong>.
		</p>
		<Button variant="outline" size="sm" href="/workspaces">All workspaces</Button>
	{/if}
</div>
