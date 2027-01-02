<script lang="ts">
	// The instructions and skills the hub keeps, in the panel's table: one
	// row per entry with its kind, where and when it applies, the version
	// that is published and the drafts that wait. Searched (the words
	// marked), filtered by kind, place and standing, sorted by its columns
	// and paged. With a `place` (a workspace's page, a project's) the rows
	// are the entries that reach it, and the place column says how.
	import type { ColumnDef } from '@tanstack/table-core';
	import type { HarnessEntry, HarnessOn } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import DataTable from '#lib/components/data-table/DataTable.svelte';
	import FacetFilter, { type Facet } from '#lib/components/data-table/FacetFilter.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { renderSnippet } from '#lib/components/ui/data-table/index.js';
	import { fmtBytes, fmtDuration, plural } from '#lib/format.js';
	import {
		EVERYWHERE,
		KIND_LABEL,
		STANDING_LABEL,
		UNREAD_WHY,
		appliesOf,
		placeOf,
		projectFor,
		reachLabel,
		reachOf,
		scopeKey,
		scopeLabel,
		standing,
		whenText,
		whoOf,
		type Reach,
		type Standing
	} from '#lib/harness.js';
	import { ON_LABEL, onSummary } from '#lib/harness-machines.js';
	import { live } from '#lib/live/store.svelte.js';
	import { searchWords } from '#lib/match.js';
	import RemoveDialog from './RemoveDialog.svelte';
	import StateBadge from './StateBadge.svelte';

	let {
		entries,
		machines = [],
		loading = false,
		search = $bindable(''),
		sort = $bindable('name'),
		page = $bindable(1),
		size = $bindable(25),
		kinds = $bindable([]),
		places = $bindable([]),
		standings = $bindable([]),
		hidden = $bindable([]),
		place = null,
		emptyText
	}: {
		entries: HarnessEntry[];
		/** How the entries stand on the machines. */
		machines?: HarnessOn[];
		/** The page the table is on: a workspace, or one project of it. Only
		 * the entries that reach it are rows. */
		place?: { ws: string; project: string | null } | null;
		/** What an empty table says, where the default does not fit. */
		emptyText?: string;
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
	const HELD = 'held';
	const COPIED = 'copied';

	type Row = {
		e: HarnessEntry;
		stands: Standing;
		under: string[];
		/** What its machines have of it; null where none said so. */
		on: ReturnType<typeof onSummary>;
		/** The project a workspace's entry is for, by its `paths`. */
		project: string | null;
		/** How the entry reaches `place`; null without one. */
		reach: Reach | null;
		/** What the place filter and the place column go by. */
		at: string;
		where: string;
	};
	const REACH_ORDER: Reach[] = ['project', 'workspace', 'everywhere'];
	/** The table's own width from which every column has room. */
	const WIDE = 1060;
	/** Below it the rows are cards. */
	const CARDS = 640;
	let width = $state(0);
	// NOTE: between the two these show under their neighbours, not as columns
	const shed = $derived(width >= CARDS && width < WIDE ? ['kind', 'drafts'] : []);
	let selected = $state<string[]>([]);
	let removing = $state.raw<HarnessEntry[] | null>(null);
	const onOf = $derived(Map.groupBy(machines, (on) => on.entry));
	const all = $derived<Row[]>(
		entries.flatMap((e) => {
			const reach = place ? reachOf(e, place.ws, place.project) : null;
			if (place && !reach) return [];
			const stands = standing(e);
			const project = projectFor(e);
			const on = onSummary(onOf.get(e.id) ?? [], e);
			return {
				e,
				stands,
				under: [
					stands,
					...(e.drafts.length ? [WAITING] : []),
					...(on?.held.length ? [HELD] : []),
					...(e.published?.found?.project ? [COPIED] : [])
				],
				on,
				project,
				reach,
				at: reach ?? scopeKey(e.scope),
				where: reach
					? reachLabel(reach, appliesOf(e), live.wsName(place?.ws ?? ''), place?.project ?? project)
					: project
						? `${scopeLabel(e.scope)} › ${project}`
						: scopeLabel(e.scope)
			};
		})
	);
	const rows = $derived(
		all.filter(
			(r) =>
				(!kinds.length || kinds.includes(r.e.kind)) &&
				(!places.length || places.includes(r.at)) &&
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
		place
			? REACH_ORDER.map((reach) => ({
					value: reach,
					label:
						reach === 'project'
							? place.project
								? 'This project'
								: 'One project'
							: reach === 'workspace'
								? 'The workspace'
								: 'Everywhere',
					count: count((r) => r.reach === reach)
				})).filter((f) => f.count || places.includes(f.value))
			: [...new Set(all.map((r) => r.at))].sort().map((key) => ({
					value: key,
					label: key === EVERYWHERE ? 'Everywhere' : key,
					count: count((r) => r.at === key)
				}))
	);
	const standingOptions = $derived<Facet[]>(
		[
			{ value: WAITING, label: 'Drafts waiting' },
			{ value: HELD, label: 'Held back on a machine' },
			{ value: COPIED, label: 'Copied from a project' },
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
			r.where,
			whenText(appliesOf(r.e)),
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
			meta: { label: 'Name', cellClass: 'min-w-48 whitespace-normal' }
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
			// NOTE: on a place's page its own entries first, then the wider ones
			accessorFn: (r) =>
				r.reach
					? `${REACH_ORDER.indexOf(r.reach)} ${r.project ?? ''}`
					: `${r.at} ${r.project ?? ''}`,
			header: 'For',
			cell: ({ row }) => renderSnippet(plainCell, { text: row.original.where }),
			meta: {
				label: 'For',
				cellClass: 'min-w-28 whitespace-normal',
				title: 'Everywhere, a workspace, or one project of it (by the paths of its frontmatter)'
			}
		},
		{
			id: 'when',
			accessorFn: (r) => whenText(appliesOf(r.e)),
			header: 'Claude has it',
			cell: ({ row }) => renderSnippet(whenCell, row.original),
			meta: {
				label: 'Claude has it',
				cellClass: 'whitespace-normal',
				title: 'Always, or when it touches files that match the paths of the frontmatter'
			}
		},
		{
			id: 'published',
			accessorFn: (r) => r.e.published?.decided_at ?? 0,
			header: 'Published',
			cell: ({ row }) => renderSnippet(publishedCell, row.original),
			meta: { label: 'Published', cellClass: 'whitespace-normal' }
		},
		{
			id: 'machines',
			accessorFn: (r) => (r.on ? `${r.on.held.length ? 0 : 1} ${r.on.label}` : '2'),
			header: 'Machines',
			cell: ({ row }) => renderSnippet(machinesCell, row.original),
			meta: {
				label: 'Machines',
				title: 'How many machines have the published version, and what holds the others back'
			}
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
		<span class="line-clamp-1 text-[11px] break-all text-muted-foreground" title={placeOf(r.e)}
			>{#if shed.length}<Highlight text={KIND_LABEL[r.e.kind]} {words} />&nbsp;·&nbsp;{/if}<span
				class="font-mono"><Highlight text={placeOf(r.e)} {words} /></span
			></span
		>
	</a>
{/snippet}

{#snippet plainCell({ text }: { text: string })}
	<span class="text-xs text-muted-foreground"><Highlight {text} {words} /></span>
{/snippet}

{#snippet whenCell(r: Row)}
	{@const applies = appliesOf(r.e)}
	<span
		class="line-clamp-1 max-w-40 text-xs break-all text-muted-foreground {applies.when === 'paths'
			? 'font-mono'
			: ''}"
		title={applies.when === 'paths'
			? applies.globs.join('\n')
			: applies.when === 'unread'
				? UNREAD_WHY
				: undefined}
	>
		{#if applies.when === 'paths'}
			<Highlight text={applies.globs.join(', ')} {words} />
		{:else if applies.when === 'unread'}
			not known
		{:else}
			always
		{/if}
	</span>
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
				<span class="line-clamp-1 max-w-48 break-all text-muted-foreground"
					><Highlight text={r.e.published.note} {words} /></span
				>
			{/if}
		</span>
	{:else}
		<StateBadge state={r.stands} />
	{/if}
	{#if shed.length && r.e.drafts.length}
		<span class="mt-1 block">{@render draftsCell(r)}</span>
	{/if}
{/snippet}

{#snippet machinesCell(r: Row)}
	{#if r.on}
		<a
			href="/harness/{r.e.id}"
			class="inline-flex flex-wrap items-center gap-x-1.5 gap-y-1 text-xs hover:underline"
			title={r.on.title}
			data-testid="harness-row-on"
		>
			<span class="text-muted-foreground tabular-nums">{r.on.label}</span>
			{#each r.on.held as kind (kind)}
				<span
					class="rounded-full border px-1.5 text-[11px] {kind === 'failed'
						? 'border-critical/60 bg-critical/10'
						: 'border-warning/60 bg-warning/10'}">{ON_LABEL[kind]}</span
				>
			{/each}
		</a>
	{:else}
		<span class="text-xs text-muted-foreground">—</span>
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
			<span>{KIND_LABEL[r.e.kind]} · {r.where}</span>
			{@render publishedCell(r)}
			{#if r.on}<span>on {@render machinesCell(r)}</span>{/if}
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
		label="For"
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

{#snippet bulk(ticked: Row[])}
	{@const there = ticked.filter((r) => r.stands !== 'removed')}
	<Button
		size="sm"
		variant="outline"
		disabled={!there.length}
		needs="harness:publish"
		data-testid="harness-remove-picked"
		onclick={() => (removing = there.map((r) => r.e))}
	>
		Remove {there.length}…
	</Button>
{/snippet}

<RemoveDialog entries={removing} onclose={() => (removing = null)} ondone={() => (selected = [])} />

<DataTable
	name="harness"
	{columns}
	{rows}
	rowId={(r) => String(r.e.id)}
	text={textOf}
	bind:search
	bind:sort
	bind:page
	bind:size
	bind:hidden
	{shed}
	bind:selected
	bind:width
	selectable
	{loading}
	label="Instructions and skills"
	noun="entry"
	nouns="entries"
	searchHint="Search names, notes, places"
	emptyText={all.length
		? 'No entry passes the filter.'
		: (emptyText ?? 'The hub keeps no instruction and no skill yet. Make the first one with New.')}
	rowClass={(r) => r.stands === 'removed' && 'opacity-60'}
	{filters}
	{bulk}
	{card}
	cardBelow={CARDS}
/>
