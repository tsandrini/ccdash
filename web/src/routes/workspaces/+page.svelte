<script lang="ts">
	// Workspaces: each with the machines it is on, what they have in its
	// place, and what the owner has to say about it; the archived ones below.
	import FolderPlusIcon from '@lucide/svelte/icons/folder-plus';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { lookForWorkspace } from '#lib/api/index.js';
	import ArchivedWorkspaces from '#lib/components/workspaces/ArchivedWorkspaces.svelte';
	import NewWorkspaceDialog from '#lib/components/workspaces/NewWorkspaceDialog.svelte';
	import NoWorkspaces from '#lib/components/workspaces/NoWorkspaces.svelte';
	import WorkspaceCard from '#lib/components/workspaces/WorkspaceCard.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let creating = $state(false);
	let looking = $state(false);
	let error = $state('');

	/** Asks every machine again: a directory may have come or gone since. */
	async function look() {
		looking = true;
		error = '';
		try {
			await Promise.all(workspaces.active.map((c) => lookForWorkspace(c.id)));
			await workspaces.load();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			looking = false;
		}
	}
</script>

<NewWorkspaceDialog bind:open={creating} />

<div class="@container mx-auto flex max-w-5xl flex-col gap-4 p-3 sm:p-4">
	<div class="flex flex-wrap items-start gap-x-4 gap-y-2">
		<p class="min-w-0 flex-1 basis-80 text-sm text-muted-foreground">
			A workspace is a directory that holds projects. On each machine you say which directory it is;
			ccdash moves and deletes none.
		</p>
		<div class="flex gap-2">
			<Button
				variant="ghost"
				size="sm"
				disabled={looking || !workspaces.active.length}
				{...workspaces.off}
				title="Ask every machine what it has now"
				onclick={look}><RefreshCwIcon class={looking ? 'animate-spin' : ''} /> Look again</Button
			>
			<Button size="sm" {...workspaces.off} onclick={() => (creating = true)}
				><FolderPlusIcon /> New workspace</Button
			>
		</div>
	</div>
	{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
	{#if access.limited}
		<p class="text-sm text-muted-foreground" role="status">
			This device sees only some workspaces, so it manages none.
		</p>
	{:else if !workspaces.ready}
		<p class="text-sm text-muted-foreground">Loading…</p>
	{:else}
		{#each workspaces.active as card (card.id)}
			<WorkspaceCard {card} />
		{:else}
			<NoWorkspaces oncreate={() => (creating = true)} />
		{/each}
		<ArchivedWorkspaces />
	{/if}
</div>
