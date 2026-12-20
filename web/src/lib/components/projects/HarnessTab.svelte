<script lang="ts">
	// The instructions and skills that reach a workspace, or one project of
	// it, from the hub's Harness area: the project's own (the `paths` of
	// their frontmatter lie in its directory), the workspace's, and the
	// ones for everywhere; with the drafts that wait among the place's own.
	// A new one starts from here with its place filled in. Read again
	// whenever the hub says one of them changed.
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { untrack } from 'svelte';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchHarness } from '#lib/api/index.js';
	import type { HarnessEntry } from '#lib/api/types.js';
	import HarnessTable from '#lib/components/harness/HarnessTable.svelte';
	import Waiting from '#lib/components/harness/Waiting.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { newHref, reachOf } from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';

	let { ws, project }: { ws: string; project: string | null } = $props();

	let entries = $state.raw<HarnessEntry[] | null>(null);
	let error = $state('');
	let search = $state('');
	let sort = $state('place');
	let page = $state(1);
	let size = $state(25);
	let kinds = $state<string[]>([]);
	let places = $state<string[]>([]);
	let standings = $state<string[]>([]);
	let hidden = $state<string[]>(['size']);

	async function load() {
		try {
			entries = (await fetchHarness(false)).entries;
			error = '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}

	$effect(() => {
		void live.harness;
		if (live.ready && access.can('harness:read')) untrack(load);
	});

	/** The place's own entries: everywhere's drafts wait in the Harness area. */
	const own = $derived(
		(entries ?? []).filter((entry) => {
			const reach = reachOf(entry, ws, project);
			return reach === 'project' || reach === 'workspace';
		})
	);
	const here = $derived(project ?? ws);
</script>

<section class="flex min-w-0 flex-col gap-3" data-testid="harness-place">
	<header class="flex flex-col gap-x-4 gap-y-2 sm:flex-row sm:items-start">
		<p class="min-w-0 flex-1 text-sm text-muted-foreground">
			{#if project}
				What Claude Code is to be told when it works in <span class="font-mono">{project}/</span>:
				the project's own instructions and skills, those of all of {ws}, and the ones for
				everywhere.
			{:else}
				What Claude Code is to be told in {ws}: the workspace's instructions and skills, those of
				one project of it, and the ones for everywhere.
			{/if}
			Kept in the <a href="/harness" class="underline underline-offset-2">Harness</a> area; a file
			that lies on a machine without the hub having written it (a <code>CLAUDE.md</code>, a rule, a
			skill) is not read yet.
		</p>
		<span class="flex shrink-0 gap-1.5">
			<Button
				href={newHref({ kind: 'instruction', ws, project })}
				size="sm"
				variant="outline"
				needs="harness:write"
				data-testid="harness-place-instruction"
			>
				<PlusIcon aria-hidden="true" /> Instruction
			</Button>
			<Button
				href={newHref({ kind: 'skill', ws, project })}
				size="sm"
				variant="outline"
				needs="harness:write"
				data-testid="harness-place-skill"
			>
				<PlusIcon aria-hidden="true" /> Skill
			</Button>
		</span>
	</header>

	{#if !access.can('harness:read')}
		<p class="rounded-md border p-3 text-sm text-muted-foreground">
			This key does not read instructions and skills (<code>harness:read</code>).
		</p>
	{:else if error}
		<p class="text-sm text-critical" role="alert">{error}</p>
	{:else}
		{#if own.some((entry) => entry.drafts.length)}
			<Waiting entries={own} />
		{/if}
		<HarnessTable
			entries={entries ?? []}
			loading={entries === null}
			place={{ ws, project }}
			emptyText="The hub keeps no instruction and no skill for {here} yet."
			bind:search
			bind:sort
			bind:page
			bind:size
			bind:kinds
			bind:places
			bind:standings
			bind:hidden
		/>
	{/if}
</section>
