<script lang="ts">
	// The instructions and skills the hub keeps, in the panel's table: one
	// row per entry with its kind, where it applies, the version that is
	// published and the drafts that wait. Searched (the words marked),
	// filtered by kind, place and standing, sorted by its columns and paged.
	import type { ColumnDef } from '@tanstack/table-core';
	import type { HarnessEntry } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import DataTable from '#lib/components/data-table/DataTable.svelte';
	import FacetFilter, { type Facet } from '#lib/components/data-table/FacetFilter.svelte';
	import { renderSnippet } from '#lib/components/ui/data-table/index.js';
	import { fmtBytes, fmtDuration, plural } from '#lib/format.js';
	import {
		EVERYWHERE,
		KIND_LABEL,
		STANDING_LABEL,
		placeOf,
		scopeKey,
		scopeLabel,
		standing,
		whoOf,
		type Standing
	} from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';
	import { searchWords } from '#lib/match.js';
	import StateBadge from './StateBadge.svelte';

	let {
		entries,
		loading = false,
		search = $bindable(''),
		sort = $bindable('name'),
		page = $bindable(1),
		size = $bindable(25),
		kinds = $bindable([]),
		places = $bindable([]),
		standings = $bindable([]),
		hidden = $bindable([])
	}: {
		entries: HarnessEntry[];
		loading?: boolean;
		search?: string;
		sort?: string;
		page?: number;
		size?: number;
		/** The kinds, places and standings picked; none picks all. */
		kinds?: string[];
		places?: string[];
		standings?: string[];
		/** The ids of the columns not shown. */
		hidden?: string[];
	} = $props();

	/** What the standing filter offers beyond how an entry stands. */
	const WAITING = 'waiting';

	type Row = { e: HarnessEntry; stands: Standing; under: string[] };
	const all = $derived<Row[]>(
		entries.map((e) => {
			const stands = standing(e);
			return { e, stands, under: e.drafts.length ? [stands, WAITING] : [stands] };
		})
	);
	const rows = $derived(
		all.filter(
			(r) =>
				(!kinds.length || kinds.includes(r.e.kind)) &&
				(!places.length || places.includes(scopeKey(r.e.scope))) &&
				(!standings.length || standings.some((s) => r.under.includes(s)))
		)
	);
	const count = (pick: (r: Row) => boolean) => all.filter(pick).length;
	const kindOptions = $derived<Facet[]>(
		(['instruction', 'skill'] as const).map((kind) => ({
			value: kind,
			label: `${KIND_LABEL[kind]}s`,
			count: count((r) => r.e.kind === kind)
		}))
	);
	const placeOptions = $derived<Facet[]>(
		[...new Set(all.map((r) => scopeKey(r.e.scope)))].sort().map((key) => ({
			value: key,
			label: key === EVERYWHERE ? 'Everywhere' : key,
			count: count((r) => scopeKey(r.e.scope) === key)
		}))
	);
	const standingOptions = $derived<Facet[]>(
		[
			{ value: WAITING, label: 'Drafts waiting' },
			...(['published', 'unpublished', 'removed'] as const).map((value) => ({
				value,
				label: STANDING_LABEL[value]
			}))
		]
			.map((f) => ({ ...f, count: count((r) => r.under.includes(f.value)) }))
			.filter((f) => f.count || standings.includes(f.value))
	);
	const words = $derived(searchWords(search));

	const textOf = (r: Row) =>
		[
			r.e.name,
			KIND_LABEL[r.e.kind],
			scopeLabel(r.e.scope),
			STANDING_LABEL[r.stands],
			placeOf(r.e),
			r.e.published?.note ?? '',
			...r.e.drafts.flatMap((d) => [d.note, whoOf(d.origin)])
		].join(' ');
	const ago = (at: number) => `${fmtDuration(Math.max(0, live.now - at))} ago`;

	const columns: ColumnDef<Row>[] = [
		{
			id: 'name',
			accessorFn: (r) => r.e.name,
			header: 'Name',
			cell: ({ row }) => renderSnippet(nameCell, row.original),
			enableHiding: false,
			meta: { label: 'Name' }
		},
		{
			id: 'kind',
			accessorFn: (r) => r.e.kind,
			header: 'Kind',
			cell: ({ row }) => renderSnippet(plainCell, { text: KIND_LABEL[row.original.e.kind] }),
			meta: { label: 'Kind' }
		},
		{
			id: 'place',
			accessorFn: (r) => scopeKey(r.e.scope),
			header: 'Applies',
			cell: ({ row }) => renderSnippet(plainCell, { text: scopeLabel(row.original.e.scope) }),
			meta: { label: 'Applies', title: 'Everywhere, or the workspace it is for' }
		},
		{
			id: 'published',
			accessorFn: (r) => r.e.published?.decided_at ?? 0,
			header: 'Published',
			cell: ({ row }) => renderSnippet(publishedCell, row.original),
			meta: { label: 'Published' }
		},
		{
			id: 'drafts',
			accessorFn: (r) => r.e.drafts.length,
			header: 'Drafts',
			cell: ({ row }) => renderSnippet(draftsCell, row.original),
			meta: { label: 'Drafts', title: 'Changes that wait to be published or rejected' }
		},
		{
			id: 'size',
			accessorFn: (r) => r.e.published?.bytes ?? r.e.drafts[0]?.bytes ?? 0,
			header: 'Size',
			cell: ({ row }) => renderSnippet(sizeCell, row.original),
			meta: { label: 'Size', headClass: 'text-right', cellClass: 'text-right' }
		},
		{
			id: 'updated',
			accessorFn: (r) => r.e.updated_at,
			header: 'Changed',
			cell: ({ row }) => renderSnippet(plainCell, { text: ago(row.original.e.updated_at) }),
			meta: { label: 'Changed', headClass: 'text-right', cellClass: 'text-right' }
		}
	];
</script>

{#snippet nameCell(r: Row)}
	<a href="/harness/{r.e.id}" class="flex min-w-0 flex-col hover:underline">
		<span class="font-mono text-sm"><Highlight text={r.e.name} {words} /></span>
		<span class="truncate font-mono text-[11px] text-muted-foreground"
			><Highlight text={placeOf(r.e)} {words} /></span
		>
	</a>
{/snippet}

{#snippet plainCell({ text }: { text: string })}
	<span class="text-xs whitespace-nowrap text-muted-foreground"><Highlight {text} {words} /></span>
{/snippet}

{#snippet publishedCell(r: Row)}
	{#if r.stands === 'published' && r.e.published}
		<span class="flex flex-col text-xs">
			<span class="whitespace-nowrap"
				>version {r.e.published.version}
				<span class="text-muted-foreground"
					>· {r.e.published.decided_at ? ago(r.e.published.decided_at) : ''}</span
				></span
			>
			{#if r.e.published.note}
				<span class="max-w-64 truncate text-muted-foreground"
					><Highlight text={r.e.published.note} {words} /></span
				>
			{/if}
		</span>
	{:else}
		<StateBadge state={r.stands} />
	{/if}
{/snippet}

{#snippet draftsCell(r: Row)}
	{#if r.e.drafts.length}
		<a
			href="/harness/{r.e.id}?tab=drafts"
			class="inline-flex items-center gap-1.5 rounded-full border border-warning/60 bg-warning/10 px-2 py-0.5 text-xs whitespace-nowrap hover:bg-warning/20"
			title={r.e.drafts.map((d) => `version ${d.version}: ${whoOf(d.origin)}`).join('\n')}
		>
			{plural(r.e.drafts.length, 'draft')}
		</a>
	{:else}
		<span class="text-xs text-muted-foreground">—</span>
	{/if}
{/snippet}

{#snippet sizeCell(r: Row)}
	{@const v = r.e.published ?? r.e.drafts[0]}
	<span class="text-xs whitespace-nowrap text-muted-foreground tabular-nums">
		{#if v}
			{plural(v.lines, 'line')}{v.files > 1 ? ` · ${v.files} files · ${fmtBytes(v.bytes)}` : ''}
		{:else}
			—
		{/if}
	</span>
{/snippet}

{#snippet card(r: Row)}
	<div class="flex min-w-0 flex-col gap-1">
		{@render nameCell(r)}
		<span class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
			<span>{KIND_LABEL[r.e.kind]} · {scopeLabel(r.e.scope)}</span>
			{@render publishedCell(r)}
			{#if r.e.drafts.length}{@render draftsCell(r)}{/if}
			<span class="ml-auto">{ago(r.e.updated_at)}</span>
		</span>
	</div>
{/snippet}

{#snippet filters()}
	<FacetFilter
		label="Kind"
		options={kindOptions}
		bind:value={kinds}
		onchange={() => (page = 1)}
		testid="facet-harness-kind"
	/>
	<FacetFilter
		label="Applies"
		options={placeOptions}
		bind:value={places}
		onchange={() => (page = 1)}
		testid="facet-harness-place"
	/>
	<FacetFilter
		label="State"
		options={standingOptions}
		bind:value={standings}
		onchange={() => (page = 1)}
		testid="facet-harness-state"
	/>
{/snippet}

<DataTable
	{columns}
	{rows}
	rowId={(r) => String(r.e.id)}
	text={textOf}
	bind:search
	bind:sort
	bind:page
	bind:size
	bind:hidden
	{loading}
	label="Instructions and skills"
	noun="entry"
	nouns="entries"
	searchHint="Search names, notes, places"
	emptyText={entries.length
		? 'No entry passes the filter.'
		: 'The hub keeps no instruction and no skill yet. Make the first one with New.'}
	rowClass={(r) => r.stands === 'removed' && 'opacity-60'}
	{filters}
	{card}
/>
