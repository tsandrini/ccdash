<script lang="ts">
	// The Harness area: the instructions and skills the hub keeps for
	// Claude Code, with the drafts that wait for a decision above the list;
	// and, on its second tab, what the machines found on disk of the files
	// Claude Code reads, with the import of them. Read again whenever the
	// hub says one of them changed. With workspaces picked in the top bar,
	// theirs and the ones for everywhere.
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { untrack } from 'svelte';
	import type { HarnessEntry, HarnessFound, HarnessFoundCopy, HarnessOn } from '#lib/api/types.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchHarness, fetchHarnessFound, fetchHarnessMachines } from '#lib/api/index.js';
	import { access } from '#lib/access.svelte.js';
	import FoundTable from '#lib/components/harness/FoundTable.svelte';
	import HarnessTable from '#lib/components/harness/HarnessTable.svelte';
	import ImportDialog from '#lib/components/harness/ImportDialog.svelte';
	import Waiting from '#lib/components/harness/Waiting.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Tabs from '#lib/components/ui/tabs/index.js';
	import { plural } from '#lib/format.js';
	import { foundState } from '#lib/harness-found.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { ViewState } from '#lib/view.svelte.js';

	const view = new ViewState('harness', {
		q: '',
		sort: 'name',
		page: 1,
		size: 25,
		kind: [] as string[],
		at: [] as string[],
		state: [] as string[],
		cols: ['size'] as string[],
		removed: false,
		// NOTE: `kept` (the hub's entries) or `disk` (what the machines found), and the second table's view
		tab: 'kept',
		dq: '',
		dsort: 'state',
		dpage: 1,
		dsize: 25,
		dkind: [] as string[],
		dat: [] as string[],
		dstate: [] as string[],
		dcols: ['size', 'seen'] as string[]
	});

	let entries = $state.raw<HarnessEntry[] | null>(null);
	let found = $state.raw<HarnessFound[] | null>(null);
	let machines = $state.raw<HarnessOn[]>([]);
	let error = $state('');
	/** The copies the import dialog is open for. */
	let picks = $state.raw<{ item: HarnessFound; copy: HarnessFoundCopy }[] | null>(null);
	/** The entries of the workspaces the top bar picks, with everywhere's. */
	const shown = $derived.by(() => {
		const picked = scope.current.ws;
		if (!entries || !picked.length) return entries;
		return entries.filter(
			(entry) => entry.scope.at === 'everywhere' || picked.includes(entry.scope.workspace)
		);
	});

	/** What the machines found in the workspaces the top bar picks, and in
	 * their Claude directories. */
	const shownFound = $derived.by(() => {
		const picked = scope.current.ws;
		if (!found || !picked.length) return found;
		return found.filter((item) => item.workspace === null || picked.includes(item.workspace));
	});
	/** How many of them the hub does not hold as they are. */
	const open = $derived(
		(shownFound ?? []).filter((item) => ['absent', 'differs', 'split'].includes(foundState(item)))
			.length
	);

	async function load() {
		// NOTE: each list by itself: one that fails does not take the other with it
		const [kept, disk, on] = await Promise.allSettled([
			fetchHarness(view.value.removed),
			fetchHarnessFound(),
			fetchHarnessMachines()
		]);
		if (kept.status === 'fulfilled') entries = kept.value.entries;
		if (disk.status === 'fulfilled') found = disk.value.found;
		if (on.status === 'fulfilled') machines = on.value.machines;
		const failed = [kept, disk, on].find((one) => one.status === 'rejected');
		if (failed?.reason instanceof Unauthorized) live.needToken = true;
		error =
			failed && !(failed.reason instanceof Unauthorized) ? (failed.reason as Error).message : '';
	}

	$effect(() => {
		void live.harness;
		void view.value.removed;
		if (live.ready && access.can('harness:read')) untrack(load);
	});
</script>

<svelte:head>
	<title>Harness · ccdash</title>
</svelte:head>

<div class="mx-auto flex max-w-7xl flex-col gap-4 p-3 sm:p-4">
	<header class="flex flex-wrap items-start gap-x-4 gap-y-2">
		<div class="min-w-0 flex-1">
			<h1 class="text-lg font-semibold">Harness</h1>
			<p class="max-w-prose text-sm text-muted-foreground">
				What Claude Code is told on your machines: instructions (rules) and skills, kept here with
				every version. A change is a draft until it is published; what is published is written to
				every machine that has its workspace.
			</p>
			<p class="max-w-prose text-xs text-muted-foreground" data-testid="harness-writes">
				A file ccdash did not write is never touched: where one has the name already, the machine
				says so here and keeps it.
			</p>
		</div>
		<Button href="/harness/new" size="sm" needs="harness:write" data-testid="harness-new">
			<PlusIcon class="size-4" aria-hidden="true" /> New
		</Button>
	</header>

	{#if error}
		<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
			{error}
		</p>
	{/if}

	<Waiting entries={shown ?? []} />

	<Tabs.Root value={view.value.tab} onValueChange={(value) => (view.value.tab = value)}>
		<Tabs.List class="w-fit">
			<Tabs.Trigger value="kept" data-testid="harness-tab-kept">
				Kept by the hub{shown ? ` · ${shown.length}` : ''}
			</Tabs.Trigger>
			<Tabs.Trigger value="disk" data-testid="harness-tab-disk">
				On disk{shownFound ? ` · ${shownFound.length}` : ''}
				{#if open}
					<span
						class="rounded-full border border-warning/60 bg-warning/10 px-1.5 text-[11px] tabular-nums"
						title="{plural(open, 'file')} the hub does not hold as {open === 1
							? 'it is'
							: 'they are'} on disk"
						data-testid="harness-disk-open">{open}</span
					>
				{/if}
			</Tabs.Trigger>
		</Tabs.List>
	</Tabs.Root>

	{#if view.value.tab === 'disk'}
		<p class="max-w-prose text-sm text-muted-foreground" data-testid="harness-disk-about">
			The <span class="font-mono">CLAUDE.md</span> files, rules and skills the machines have on disk,
			as their collectors last reported them: in each machine's Claude directory, in a workspace's root
			and in the projects under it. Import takes one into the hub as an entry, as a draft or published
			as it is.
		</p>
		<FoundTable
			found={shownFound ?? []}
			emptyText={found?.length
				? 'No machine reported such a file for the workspaces picked above, and none in a Claude directory.'
				: undefined}
			loading={!found && !error}
			bind:search={view.value.dq}
			bind:sort={view.value.dsort}
			bind:page={view.value.dpage}
			bind:size={view.value.dsize}
			bind:kinds={view.value.dkind}
			bind:places={view.value.dat}
			bind:states={view.value.dstate}
			bind:hidden={view.value.dcols}
			onimport={(asked) => (picks = asked)}
		/>
	{:else}
		<HarnessTable
			entries={shown ?? []}
			{machines}
			emptyText={entries?.length
				? 'The hub keeps no instruction and no skill for the workspaces picked above, and none for everywhere.'
				: found?.length
					? 'The hub keeps no instruction and no skill yet. Make the first one with New, or import what lies on your machines (On disk).'
					: undefined}
			loading={!entries && !error}
			bind:search={view.value.q}
			bind:sort={view.value.sort}
			bind:page={view.value.page}
			bind:size={view.value.size}
			bind:kinds={view.value.kind}
			bind:places={view.value.at}
			bind:standings={view.value.state}
			bind:hidden={view.value.cols}
		/>

		<label class="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
			<input type="checkbox" bind:checked={view.value.removed} class="accent-primary" />
			removed ones too
		</label>
	{/if}

	<ImportDialog {picks} {entries} {found} onclose={() => (picks = null)} ondone={load} />
</div>
