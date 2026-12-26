<script lang="ts">
	// The instructions and skills that reach a workspace, or one project of
	// it, from the hub's Harness area: the project's own (the `paths` of
	// their frontmatter lie in its directory), the workspace's, and the
	// ones for everywhere; with the drafts that wait among the place's own.
	// A new one starts from here with its place filled in. Below them, what
	// the machines found on disk for the place (its own files, the
	// workspace's, the Claude directories'), with the import. Read again
	// whenever the hub says one of them changed.
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { untrack } from 'svelte';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchHarness, fetchHarnessFound, fetchHarnessMachines } from '#lib/api/index.js';
	import type { HarnessEntry, HarnessFound, HarnessFoundCopy, HarnessOn } from '#lib/api/types.js';
	import FoundTable from '#lib/components/harness/FoundTable.svelte';
	import HarnessTable from '#lib/components/harness/HarnessTable.svelte';
	import ImportDialog from '#lib/components/harness/ImportDialog.svelte';
	import Waiting from '#lib/components/harness/Waiting.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { newHref, reachOf } from '#lib/harness.js';
	import { foundReach } from '#lib/harness-found.js';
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
	let found = $state.raw<HarnessFound[] | null>(null);
	let machines = $state.raw<HarnessOn[]>([]);
	let disk = $state({
		search: '',
		sort: 'state',
		page: 1,
		size: 25,
		kinds: [] as string[],
		places: [] as string[],
		states: [] as string[],
		hidden: ['size', 'seen'] as string[]
	});
	/** The copies the import dialog is open for. */
	let picks = $state.raw<{ item: HarnessFound; copy: HarnessFoundCopy }[] | null>(null);

	async function load() {
		// NOTE: each list by itself: one that fails does not take the other with it
		const [kept, lying, on] = await Promise.allSettled([
			fetchHarness(false),
			fetchHarnessFound(),
			fetchHarnessMachines()
		]);
		if (kept.status === 'fulfilled') entries = kept.value.entries;
		if (lying.status === 'fulfilled') found = lying.value.found;
		if (on.status === 'fulfilled') machines = on.value.machines;
		const failed = [kept, lying, on].find((one) => one.status === 'rejected');
		if (failed?.reason instanceof Unauthorized) live.needToken = true;
		error =
			failed && !(failed.reason instanceof Unauthorized) ? (failed.reason as Error).message : '';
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
	/** Whether a machine found anything that reaches the place. */
	const lies = $derived((found ?? []).some((item) => foundReach(item, ws, project) !== null));
</script>

<section class="flex min-w-0 flex-col gap-3" data-testid="harness-place">
	<header class="flex flex-col gap-x-4 gap-y-2 sm:flex-row sm:items-start">
		<p class="min-w-0 flex-1 text-sm text-muted-foreground">
			{#if project}
				What Claude Code is to be told when it works in <span class="font-mono">{project}/</span>:
				the project's own instructions and skills, those of all of {live.wsName(ws)}, and the ones
				for everywhere.
			{:else}
				What Claude Code is to be told in {live.wsName(ws)}: the workspace's instructions and
				skills, those of one project of it, and the ones for everywhere.
			{/if}
			Kept in the <a href="/harness" class="underline underline-offset-2">Harness</a> area; what
			lies on the machines' disks for {here} is listed below them.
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
			{machines}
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

		<section class="flex min-w-0 flex-col gap-2" data-testid="harness-place-disk">
			<h2 class="text-sm font-semibold">On disk</h2>
			<p class="max-w-prose text-xs text-muted-foreground">
				The <span class="font-mono">CLAUDE.md</span> files, rules and skills the machines have that
				Claude Code reads {project ? `in ${project}/` : `in ${live.wsName(ws)}`}, as their
				collectors last reported them. Import takes one into the hub; nothing on a machine changes.
			</p>
			{#if found !== null && !lies}
				<p class="rounded-md border p-3 text-sm text-muted-foreground">
					No machine reported such a file for {here}.
				</p>
			{:else}
				<FoundTable
					found={found ?? []}
					loading={found === null}
					place={{ ws, project }}
					bind:search={disk.search}
					bind:sort={disk.sort}
					bind:page={disk.page}
					bind:size={disk.size}
					bind:kinds={disk.kinds}
					bind:places={disk.places}
					bind:states={disk.states}
					bind:hidden={disk.hidden}
					onimport={(asked) => (picks = asked)}
				/>
			{/if}
		</section>
		<ImportDialog {picks} {entries} {found} onclose={() => (picks = null)} ondone={load} />
	{/if}
</section>
