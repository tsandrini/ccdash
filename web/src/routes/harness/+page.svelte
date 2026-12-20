<script lang="ts">
	// The Harness area: the instructions and skills the hub keeps for
	// Claude Code, with the drafts that wait for a decision above the list.
	// Read again whenever the hub says one of them changed. With workspaces
	// picked in the top bar, theirs and the ones for everywhere.
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { untrack } from 'svelte';
	import type { HarnessEntry } from '#lib/api/types.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchHarness } from '#lib/api/index.js';
	import { access } from '#lib/access.svelte.js';
	import HarnessTable from '#lib/components/harness/HarnessTable.svelte';
	import Waiting from '#lib/components/harness/Waiting.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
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
		cols: [] as string[],
		removed: false
	});

	let entries = $state.raw<HarnessEntry[] | null>(null);
	let error = $state('');
	/** The entries of the workspaces the top bar picks, with everywhere's. */
	const shown = $derived.by(() => {
		const picked = scope.current.ws;
		if (!entries || !picked.length) return entries;
		return entries.filter(
			(entry) => entry.scope.at === 'everywhere' || picked.includes(entry.scope.workspace)
		);
	});

	async function load() {
		try {
			entries = (await fetchHarness(view.value.removed)).entries;
			error = '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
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

<div class="mx-auto flex max-w-6xl flex-col gap-4 p-3 sm:p-4">
	<header class="flex flex-wrap items-start gap-x-4 gap-y-2">
		<div class="min-w-0 flex-1">
			<h1 class="text-lg font-semibold">Harness</h1>
			<p class="max-w-prose text-sm text-muted-foreground">
				What Claude Code is to be told on your machines: instructions (rules) and skills, kept here
				with every version. A change is a draft until it is published.
			</p>
			<!-- NOTE: until collectors write the published versions to disk -->
			<p class="max-w-prose text-xs text-muted-foreground" data-testid="harness-not-written">
				No machine is written to yet: the hub keeps, compares and decides these texts, and the files
				under <span class="font-mono">~/.claude</span> stay as they are.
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

	<HarnessTable
		entries={shown ?? []}
		emptyText={entries?.length
			? 'The hub keeps no instruction and no skill for the workspaces picked above, and none for everywhere.'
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
</div>
