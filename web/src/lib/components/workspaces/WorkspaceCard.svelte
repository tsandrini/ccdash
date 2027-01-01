<script lang="ts">
	// A workspace on the Workspaces page: what it is called, what the hub
	// keeps of it, and every machine with where it is there.
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { workspaceMenu } from '#lib/workspace-menu.js';
	import type { WorkspaceCard } from '#lib/api/types.js';
	import { live } from '#lib/live/store.svelte.js';
	import { plural } from '#lib/format.js';
	import { projectHref } from '#lib/notes.js';
	import MachineRow from './MachineRow.svelte';

	let { card }: { card: WorkspaceCard } = $props();
</script>

<section
	id={card.id}
	class="scroll-mt-20 overflow-hidden rounded-lg border bg-card target:ring-2 target:ring-ring"
	data-testid="workspace-card-{card.id}"
>
	<header
		class="flex flex-wrap items-center gap-x-3 gap-y-0.5 border-b px-3 py-2.5 data-menu-open:bg-muted"
		{@attach contextMenu(() => workspaceMenu(card.id))}
	>
		<h2 class="text-base font-semibold">
			<a class="hover:underline" href={projectHref(card.id)}>{card.name}</a>
		</h2>
		{#if card.name !== card.id}
			<span
				class="font-mono text-xs text-muted-foreground"
				title="Its identifier: links and Claude use it">{card.id}</span
			>
		{/if}
		<span class="text-xs text-muted-foreground"
			>{plural(card.projects, 'project')} · {plural(card.notes, 'note')}</span
		>
		<span class="ml-auto"
			><MoreButton
				label="More for {live.wsName(card.id)}"
				menu={() => workspaceMenu(card.id)}
			/></span
		>
	</header>
	<ul class="@container divide-y">
		{#each card.machines as machine (machine.host)}
			<MachineRow {card} {machine} />
		{:else}
			<li class="px-3 py-2 text-sm text-muted-foreground">No machine has connected yet.</li>
		{/each}
	</ul>
</section>
