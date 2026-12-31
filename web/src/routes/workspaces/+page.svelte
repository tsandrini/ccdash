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
	import InBar from '#lib/components/shell/InBar.svelte';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import type { MenuItem } from '#lib/menu.js';
	import { shell } from '#lib/shell.svelte.js';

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

	const actions = (): MenuItem[][] => [
		[
			{
				id: 'look',
				label: 'Look again',
				about: 'Ask every machine what it has now',
				icon: RefreshCwIcon,
				why:
					workspaces.why ??
					(looking ? 'Asking them' : workspaces.active.length ? null : 'There is no workspace yet'),
				run: look
			}
		]
	];
</script>

<NewWorkspaceDialog bind:open={creating} />

<div class="@container mx-auto flex max-w-5xl flex-col gap-4 p-3 sm:p-4">
	<PageHead
		title="Workspaces"
		figure={workspaces.ready ? String(workspaces.active.length) : undefined}
		about="A workspace is a directory that holds projects. On each machine you say which directory it is; ccdash moves and deletes none."
		{actions}
		scoped={false}
	/>
	<InBar place="main">
		<Button
			size="sm"
			class={shell.phone ? 'self-end' : 'h-8'}
			{...workspaces.off}
			onclick={() => (creating = true)}><FolderPlusIcon /> New workspace</Button
		>
	</InBar>
	{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
	{#if looking}
		<p class="flex items-center gap-2 text-sm text-muted-foreground" role="status">
			<RefreshCwIcon class="size-3.5 animate-spin" /> Asking every machine what it has now
		</p>
	{/if}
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
