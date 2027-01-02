<script lang="ts">
	// An entry's versions in the panel's table, the newest first: what each
	// was made from, how it stands, its note, who made it and who decided
	// it, with Compare (its difference, under the table) and Restore (a
	// draft of it again). Cards on a narrow width. Its search and sorting
	// are the table's own: the page's address holds the tab and the version.
	import type { ColumnDef } from '@tanstack/table-core';
	import type { HarnessVersion } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import DataTable from '#lib/components/data-table/DataTable.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { renderSnippet } from '#lib/components/ui/data-table/index.js';
	import { fmtDuration, fmtStamp } from '#lib/format.js';
	import { STATE_LABEL, whoOf } from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';
	import { searchWords } from '#lib/match.js';
	import StateBadge from './StateBadge.svelte';
	import { fromText } from '#lib/harness-found.js';
	import Who from './Who.svelte';

	let {
		entry,
		versions,
		busy = false,
		oncompare,
		onrestore
	}: {
		/** The entry's id, for the links to a version's text. */
		entry: number;
		versions: HarnessVersion[];
		busy?: boolean;
		oncompare: (version: number) => void;
		onrestore: (version: number) => void;
	} = $props();

	let search = $state('');
	let sort = $state('-version');
	let page = $state(1);
	let size = $state(25);
	let hidden = $state<string[]>([]);

	const words = $derived(searchWords(search));
	const ago = (at: number) => `${fmtDuration(Math.max(0, live.now - at))} ago`;
	const textOf = (v: HarnessVersion) =>
		[
			`version ${v.version}`,
			STATE_LABEL[v.state],
			v.note,
			v.found ? fromText(v.found) : '',
			whoOf(v.origin),
			whoOf(v.decided_by)
		].join(' ');
	/** A version that is neither waiting nor in force can be a draft again. */
	const restorable = (v: HarnessVersion) => v.state !== 'draft' && v.state !== 'published';

	const columns: ColumnDef<HarnessVersion>[] = [
		{
			id: 'version',
			accessorFn: (v) => v.version,
			header: 'Version',
			cell: ({ row }) => renderSnippet(versionCell, row.original),
			enableHiding: false,
			meta: { label: 'Version' }
		},
		{
			id: 'state',
			accessorFn: (v) => v.state,
			header: 'State',
			cell: ({ row }) => renderSnippet(stateCell, row.original),
			meta: { label: 'State' }
		},
		{
			id: 'note',
			accessorFn: (v) => v.note,
			header: 'Note',
			cell: ({ row }) => renderSnippet(noteCell, row.original),
			meta: { label: 'Note', cellClass: 'whitespace-normal' }
		},
		{
			id: 'made',
			accessorFn: (v) => v.created_at,
			header: 'Made',
			cell: ({ row }) => renderSnippet(madeCell, row.original),
			meta: { label: 'Made', cellClass: 'min-w-28 whitespace-normal' }
		},
		{
			id: 'decided',
			accessorFn: (v) => v.decided_at ?? 0,
			header: 'Decided',
			cell: ({ row }) => renderSnippet(decidedCell, row.original),
			meta: {
				label: 'Decided',
				title: 'Published, rejected or withdrawn: by whom and when',
				cellClass: 'min-w-28 whitespace-normal'
			}
		},
		{
			id: 'actions',
			header: '',
			cell: ({ row }) => renderSnippet(actionsCell, row.original),
			enableSorting: false,
			enableHiding: false,
			meta: { label: 'Compare, Restore', headClass: 'text-right', cellClass: 'text-right' }
		}
	];
</script>

{#snippet versionCell(v: HarnessVersion)}
	<span class="whitespace-nowrap">
		<a href="/harness/{entry}?version={v.version}" class="underline-offset-2 hover:underline"
			>{v.version}</a
		>
		{#if v.base !== null}
			<span class="text-xs text-muted-foreground">from {v.base}</span>
		{/if}
	</span>
{/snippet}

{#snippet stateCell(v: HarnessVersion)}
	<StateBadge state={v.state} />
{/snippet}

{#snippet noteCell(v: HarnessVersion)}
	<span class="flex max-w-72 min-w-44 flex-col">
		<span class="line-clamp-2">
			{#if v.note}<Highlight text={v.note} {words} />{:else}—{/if}
		</span>
		{#if v.found}
			<span
				class="line-clamp-1 font-mono text-[11px] break-all text-muted-foreground"
				title={fromText(v.found)}>from disk: <Highlight text={fromText(v.found)} {words} /></span
			>
		{/if}
	</span>
{/snippet}

{#snippet madeCell(v: HarnessVersion)}
	<span class="text-xs text-muted-foreground" title={fmtStamp(v.created_at)}>
		<Who origin={v.origin} /> · <span class="whitespace-nowrap">{ago(v.created_at)}</span>
	</span>
{/snippet}

{#snippet decidedCell(v: HarnessVersion)}
	<span
		class="text-xs text-muted-foreground"
		title={v.decided_at ? fmtStamp(v.decided_at) : undefined}
	>
		{#if v.decided_at}
			<Who origin={v.decided_by} /> · <span class="whitespace-nowrap">{ago(v.decided_at)}</span>
		{:else}
			—
		{/if}
	</span>
{/snippet}

{#snippet actionsCell(v: HarnessVersion)}
	<span class="whitespace-nowrap">
		<Button
			size="xs"
			variant="ghost"
			aria-label="Compare version {v.version}"
			data-testid="harness-compare"
			onclick={() => oncompare(v.version)}>Compare</Button
		>
		{#if restorable(v)}
			<Button
				size="xs"
				variant="ghost"
				needs="harness:write"
				disabled={busy}
				aria-label="Restore version {v.version}"
				title="Makes a draft with this version's files"
				data-testid="harness-restore"
				onclick={() => onrestore(v.version)}>Restore</Button
			>
		{/if}
	</span>
{/snippet}

{#snippet card(v: HarnessVersion)}
	<div class="flex min-w-0 flex-col gap-1">
		<span class="flex flex-wrap items-center gap-2">
			<span class="font-medium">Version {@render versionCell(v)}</span>
			<StateBadge state={v.state} />
			<span class="ml-auto">{@render actionsCell(v)}</span>
		</span>
		{#if v.note}
			<span class="text-sm"><Highlight text={v.note} {words} /></span>
		{/if}
		<span class="flex flex-wrap gap-x-2 text-xs text-muted-foreground">
			<span title={fmtStamp(v.created_at)}
				>made by <Who origin={v.origin} /> ·
				<span class="whitespace-nowrap">{ago(v.created_at)}</span></span
			>
			{#if v.decided_at}
				<span title={fmtStamp(v.decided_at)}
					>decided by <Who origin={v.decided_by} /> ·
					<span class="whitespace-nowrap">{ago(v.decided_at)}</span></span
				>
			{/if}
		</span>
	</div>
{/snippet}

<DataTable
	name="harness-versions"
	{columns}
	rows={versions}
	rowId={(v) => String(v.version)}
	text={textOf}
	bind:search
	bind:sort
	bind:page
	bind:size
	bind:hidden
	label="Versions"
	noun="version"
	searchHint="Search notes, who, state"
	emptyText="This entry has no version."
	{card}
/>
