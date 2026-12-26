<script lang="ts">
	// A project's page asked for a name that is no project: a directory a
	// machine has (it can be added), a removed project (it can be
	// restored), or neither.
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchDirectories } from '#lib/api/index.js';
	import type { Tombstone } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';
	import { removalText } from '#lib/project-registry.js';
	import NewProjectDialog from './NewProjectDialog.svelte';
	import RestoreProjectDialog from './RestoreProjectDialog.svelte';

	let {
		ws,
		name,
		stone
	}: {
		ws: string;
		name: string;
		/** Its removal, when it was a project. */
		stone: Tombstone | null;
	} = $props();

	/** The connected machines that have a directory of that name; null while asked. */
	let holders = $state<string[] | null>(null);
	let adding = $state(false);
	let restoring = $state(false);

	$effect(() => {
		const [w, n] = [ws, name];
		holders = null;
		// NOTE: which directories there are is said to a token that manages projects
		if (stone || !access.can('projects:manage')) return;
		fetchDirectories(w)
			.then(async (first) => {
				const rest = await Promise.all(
					first.hosts.filter((h) => h !== first.host).map((h) => fetchDirectories(w, h))
				);
				if (w !== ws || n !== name) return;
				holders = [first, ...rest]
					.filter((d) => d.directories.some((x) => x.name === n && x.standing === 'none'))
					.flatMap((d) => (d.host ? [d.host] : []));
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				holders = [];
			});
	});
</script>

<NewProjectDialog bind:open={adding} workspace={ws} existing={name} machine={holders?.[0]} />
<RestoreProjectDialog bind:open={restoring} {ws} {stone} />

<div
	class="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-lg border bg-card p-3 text-sm"
	role="status"
	data-testid="not-a-project"
>
	{#if stone}
		<p class="min-w-0 flex-1">
			<strong class="font-semibold">{name}</strong> was a project of {live.wsName(ws)},
			{removalText(stone.removed_at, stone.notes, live.now)}. Sessions file nothing under it until
			it is restored.
		</p>
		<Button size="sm" needs="projects:manage" onclick={() => (restoring = true)}>Restore…</Button>
	{:else if holders?.length}
		<p class="min-w-0 flex-1">
			<strong class="font-semibold">{name}</strong> is a directory, not a project in ccdash:
			sessions start in a project and file their notes under one.
			<span class="text-xs text-muted-foreground">On {holders.join(', ')}.</span>
		</p>
		<Button size="sm" needs="projects:manage" onclick={() => (adding = true)}>Add it</Button>
	{:else}
		<p class="min-w-0 flex-1">
			<strong class="font-semibold">{name}</strong> is not a project of {live.wsName(
				ws
			)}{holders === null && access.can('projects:manage')
				? '.'
				: holders
					? ': no connected machine has a directory of that name.'
					: '.'}
		</p>
		<Button variant="outline" size="sm" href={projectHref(ws)}>The workspace's projects</Button>
	{/if}
</div>
