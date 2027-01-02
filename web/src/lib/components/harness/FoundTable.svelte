<script lang="ts">
	// What the machines found on disk of the files Claude Code reads, in
	// the panel's table: one row per `CLAUDE.md`, rule and skill with where
	// it lies, the machines that have it, when Claude has it and how it
	// stands to the hub's entries (its size and when it was last seen are
	// columns to turn on). Searched, filtered by kind, place and
	// state, sorted (what asks for a decision first) and paged. A row
	// that can be imported has the button for it, ticked rows are imported
	// together. With a `place` (a workspace's page, a project's) the rows
	// are the items that reach it.
	import type { ColumnDef } from '@tanstack/table-core';
	import type { HarnessFound, HarnessFoundCopy } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import DataTable from '#lib/components/data-table/DataTable.svelte';
	import FacetFilter, { type Facet } from '#lib/components/data-table/FacetFilter.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { renderSnippet } from '#lib/components/ui/data-table/index.js';
	import { fmtDuration, plural } from '#lib/format.js';
	import { EVERYWHERE, UNREAD_WHY, whenText, type Reach } from '#lib/harness.js';
	import {
		FOUND_KIND_LABEL,
		FOUND_STATES,
		FOUND_STATE_LABEL,
		foundHref,
		foundPath,
		foundPlace,
		foundPlaceKey,
		foundReach,
		foundReachLabel,
		foundState,
		importable,
		sizeText,
		type FoundState
	} from '#lib/harness-found.js';
	import { live } from '#lib/live/store.svelte.js';
	import { searchWords } from '#lib/match.js';
	import FoundBadge from './FoundBadge.svelte';

	type Pick = { item: HarnessFound; copy: HarnessFoundCopy };

	let {
		found,
		loading = false,
		search = $bindable(''),
		sort = $bindable('state'),
		page = $bindable(1),
		size = $bindable(25),
		kinds = $bindable([]),
		places = $bindable([]),
		states = $bindable([]),
		hidden = $bindable([]),
		place = null,
		emptyText,
		onimport
	}: {
		found: HarnessFound[];
		/** The page the table is on: a workspace, or one project of it. Only
		 * the items that reach it are rows. */
		place?: { ws: string; project: string | null } | null;
		/** What an empty table says, where the default does not fit. */
		emptyText?: string;
		loading?: boolean;
		search?: string;
		sort?: string;
		page?: number;
		size?: number;
		/** The kinds, places and states picked; none picks all. */
		kinds?: string[];
		places?: string[];
		states?: string[];
		/** The ids of the columns not shown. */
		hidden?: string[];
		/** Asked to import these copies: the page opens the dialog. */
		onimport: (picks: Pick[]) => void;
	} = $props();

	type Row = {
		item: HarnessFound;
		/** The copy most machines have: what the row says of the item. */
		copy: HarnessFoundCopy;
		state: FoundState;
		machines: string[];
		reach: Reach | null;
		/** What the place filter and the place column go by. */
		at: string;
		where: string;
		/** The one copy an import of this row takes; null for an item the
		 * machines differ on, and for one there is nothing to import of. */
		pick: Pick | null;
	};
	const REACH_ORDER: Reach[] = ['project', 'workspace', 'everywhere'];
	let selected = $state<string[]>([]);

	const all = $derived<Row[]>(
		found.flatMap((item) => {
			const copy = item.copies[0];
			const reach = place ? foundReach(item, place.ws, place.project) : null;
			if (!copy || (place && !reach)) return [];
			return {
				item,
				copy,
				state: foundState(item),
				machines: [...new Set(item.copies.flatMap((one) => one.machines))].sort(),
				reach,
				at: reach ?? foundPlaceKey(item),
				where:
					reach && place ? foundReachLabel(item, reach, place.ws, place.project) : foundPlace(item),
				pick: item.copies.length === 1 && importable(copy) ? { item, copy } : null
			};
		})
	);
	const rows = $derived(
		all.filter(
			(r) =>
				(!kinds.length || kinds.includes(r.item.kind)) &&
				(!places.length || places.includes(r.at)) &&
				(!states.length || states.includes(r.state))
		)
	);
	const count = (pick: (r: Row) => boolean) => all.filter(pick).length;
	const kindOptions = $derived<Facet[]>(
		(['file', 'rule', 'skill'] as const)
			.map((kind) => ({
				value: kind,
				label: `${FOUND_KIND_LABEL[kind]}s`,
				count: count((r) => r.item.kind === kind)
			}))
			.filter((f) => f.count || kinds.includes(f.value))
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
	const stateOptions = $derived<Facet[]>(
		FOUND_STATES.map((value) => ({
			value,
			label: FOUND_STATE_LABEL[value],
			count: count((r) => r.state === value)
		})).filter((f) => f.count || states.includes(f.value))
	);
	const words = $derived(searchWords(search));

	const textOf = (r: Row) =>
		[
			foundPath(r.item),
			r.item.name ?? '',
			FOUND_KIND_LABEL[r.item.kind],
			r.where,
			r.machines.join(' '),
			whenText(r.copy.applies),
			FOUND_STATE_LABEL[r.state],
			r.copy.standing.is === 'absent' ? '' : r.copy.standing.name,
			...r.item.copies.flatMap((one) => [one.link ?? '', one.problem ?? ''])
		].join(' ');
	const ago = (at: number) => `${fmtDuration(Math.max(0, live.now - at))} ago`;
	const rowId = (r: Row) => String(r.copy.id);
	/** The table's own width from which every column has room. */
	const WIDE = 1060;
	/** Below it the rows are cards. */
	const CARDS = 860;
	let width = $state(0);
	// NOTE: between the two it shows under the file, not as a column
	const shed = $derived(width >= CARDS && width < WIDE ? ['place'] : []);
	/** The copies an import of the ticked rows takes. */
	const picksOf = (ticked: Row[]): Pick[] => ticked.flatMap((r) => (r.pick ? [r.pick] : []));

	const columns: ColumnDef<Row>[] = [
		{
			id: 'path',
			accessorFn: (r) => foundPath(r.item),
			header: 'File',
			cell: ({ row }) => renderSnippet(pathCell, row.original),
			enableHiding: false,
			meta: { label: 'File', cellClass: 'min-w-64 whitespace-normal' }
		},
		{
			id: 'place',
			// NOTE: on a place's page its own items first, then the wider ones
			accessorFn: (r) =>
				r.reach
					? `${REACH_ORDER.indexOf(r.reach)} ${r.item.project ?? ''}`
					: `${r.at} ${r.item.project ?? ''}`,
			header: 'For',
			cell: ({ row }) => renderSnippet(plainCell, { text: row.original.where }),
			meta: {
				label: 'For',
				cellClass: 'min-w-28 whitespace-normal',
				title:
					'A machine’s Claude directory is for everywhere; else the workspace or the project it lies in'
			}
		},
		{
			id: 'machines',
			accessorFn: (r) => r.machines.join(' '),
			header: 'On',
			cell: ({ row }) => renderSnippet(machinesCell, row.original),
			meta: {
				label: 'On',
				title: 'The machines that reported it',
				cellClass: 'min-w-40 whitespace-normal'
			}
		},
		{
			id: 'when',
			accessorFn: (r) => whenText(r.copy.applies),
			header: 'Claude has it',
			cell: ({ row }) => renderSnippet(whenCell, row.original),
			meta: {
				label: 'Claude has it',
				cellClass: 'whitespace-normal',
				title: 'Always, or when it touches files that match the paths of the frontmatter'
			}
		},
		{
			id: 'state',
			// NOTE: what asks for a decision first
			accessorFn: (r) => FOUND_STATES.indexOf(r.state),
			header: 'In the hub',
			cell: ({ row }) => renderSnippet(stateCell, row.original),
			meta: {
				label: 'In the hub',
				title: 'How what lies on disk stands to the hub’s entries',
				cellClass: 'min-w-36 whitespace-normal'
			}
		},
		{
			id: 'size',
			accessorFn: (r) => r.copy.bytes,
			header: 'Size',
			cell: ({ row }) => renderSnippet(plainCell, { text: sizeText(row.original.copy) }),
			meta: { label: 'Size', headClass: 'text-right', cellClass: 'text-right' }
		},
		{
			id: 'seen',
			accessorFn: (r) => r.copy.seen_at,
			header: 'Seen',
			cell: ({ row }) => renderSnippet(plainCell, { text: ago(row.original.copy.seen_at) }),
			meta: {
				label: 'Seen',
				title: 'When a machine last reported it',
				headClass: 'text-right',
				cellClass: 'text-right'
			}
		},
		{
			id: 'act',
			header: '',
			enableSorting: false,
			enableHiding: false,
			cell: ({ row }) => renderSnippet(actCell, row.original),
			meta: { label: 'Import', headClass: 'w-0', cellClass: 'pr-2 text-right' }
		}
	];
</script>

{#snippet pathCell(r: Row)}
	<a
		href={foundHref(r.copy)}
		class="flex max-w-[26rem] min-w-0 flex-col hover:underline"
		data-testid="found-row"
	>
		<span class="font-mono text-sm"><Highlight text={foundPath(r.item)} {words} /></span>
		<span
			class="line-clamp-1 text-[11px] break-all text-muted-foreground"
			title={r.copy.link ?? undefined}
		>
			<Highlight
				text={FOUND_KIND_LABEL[r.item.kind]}
				{words}
			/>{#if shed.length}&nbsp;·&nbsp;<Highlight text={r.where} {words} />{/if}{#if r.copy.link}, a
				link to
				<span class="font-mono"><Highlight text={r.copy.link} {words} /></span>{/if}
		</span>
	</a>
{/snippet}

{#snippet plainCell({ text }: { text: string })}
	<span class="text-xs text-muted-foreground"><Highlight {text} {words} /></span>
{/snippet}

{#snippet machinesCell(r: Row)}
	<span
		class="text-xs text-muted-foreground"
		title={r.item.copies.length > 1
			? r.item.copies.map((one) => `${one.machines.join(', ')}: ${sizeText(one)}`).join('\n')
			: undefined}
	>
		<Highlight text={r.machines.join(', ')} {words} />
	</span>
{/snippet}

{#snippet whenCell(r: Row)}
	{@const applies = r.copy.applies}
	<span
		class="line-clamp-1 max-w-44 text-xs break-all text-muted-foreground {applies.when === 'paths'
			? 'font-mono'
			: ''}"
		title={applies.when === 'paths'
			? applies.globs.join('\n')
			: applies.when === 'unread' && r.copy.problem === null
				? UNREAD_WHY
				: undefined}
	>
		{#if r.copy.problem !== null}
			—
		{:else if applies.when === 'paths'}
			<Highlight text={applies.globs.join(', ')} {words} />
		{:else if applies.when === 'unread'}
			not known
		{:else}
			always
		{/if}
	</span>
{/snippet}

{#snippet stateCell(r: Row)}
	{@const s = r.copy.standing}
	<span class="flex flex-wrap items-center gap-x-2 gap-y-0.5">
		<FoundBadge
			state={r.state}
			title={r.state === 'unread'
				? (r.copy.problem ?? undefined)
				: r.state === 'split'
					? `${plural(r.item.copies.length, 'content')} on ${plural(r.machines.length, 'machine')}`
					: undefined}
		/>
		{#if r.state !== 'split' && s.is !== 'absent'}
			<a
				href="/harness/{s.entry}{s.is === 'waiting' ? `?tab=drafts&version=${s.version}` : ''}"
				class="font-mono text-xs text-muted-foreground hover:underline"
				>{s.name} <span class="font-sans">v{s.version}</span></a
			>
		{/if}
		{#if r.state === 'unread' && r.copy.problem}
			<span
				class="line-clamp-2 max-w-40 text-xs leading-tight whitespace-normal text-muted-foreground"
				title={r.copy.problem}
				data-testid="found-problem"><Highlight text={r.copy.problem} {words} /></span
			>
		{/if}
	</span>
{/snippet}

{#snippet actCell(r: Row)}
	{#if r.pick}
		{@const pick = r.pick}
		<Button
			size="sm"
			variant="outline"
			needs="harness:write"
			data-testid="found-import"
			onclick={() => onimport([pick])}
		>
			Import…
		</Button>
	{:else if r.state === 'split'}
		<Button size="sm" variant="ghost" href={foundHref(r.copy)} data-testid="found-compare">
			Compare
		</Button>
	{/if}
{/snippet}

{#snippet card(r: Row)}
	<div class="flex min-w-0 flex-col gap-1.5">
		{@render pathCell(r)}
		<span class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
			<span>{r.where} · on {r.machines.join(', ')}</span>
			{@render stateCell(r)}
			<span class="ml-auto">{@render actCell(r)}</span>
		</span>
	</div>
{/snippet}

{#snippet filters()}
	<FacetFilter
		label="Kind"
		options={kindOptions}
		bind:value={kinds}
		onchange={() => (page = 1)}
		testid="facet-found-kind"
	/>
	<FacetFilter
		label="For"
		options={placeOptions}
		bind:value={places}
		onchange={() => (page = 1)}
		testid="facet-found-place"
	/>
	<FacetFilter
		label="In the hub"
		options={stateOptions}
		bind:value={states}
		onchange={() => (page = 1)}
		testid="facet-found-state"
	/>
{/snippet}

{#snippet bulk(ticked: Row[])}
	{@const picks = picksOf(ticked)}
	<Button
		size="sm"
		disabled={!picks.length}
		needs="harness:write"
		data-testid="found-import-picked"
		onclick={() => {
			onimport(picks);
			selected = [];
		}}
	>
		Import {picks.length}…
	</Button>
	{#if picks.length < ticked.length}
		<span class="text-xs text-muted-foreground"
			>{ticked.length - picks.length} of them
			{ticked.length - picks.length === 1 ? 'has' : 'have'} nothing to import as a row: in the hub already,
			not read, or differing between machines</span
		>
	{/if}
{/snippet}

<DataTable
	name="harness-found"
	{columns}
	{rows}
	{rowId}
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
	label="What the machines found on disk"
	noun="file"
	searchHint="Search paths, machines, names"
	emptyText={all.length
		? 'No file passes the filter.'
		: (emptyText ??
			'No machine has reported a CLAUDE.md, a rule or a skill yet. A collector reports what it finds when it connects.')}
	rowClass={(r) => (r.state === 'same' || r.state === 'unread') && 'opacity-70'}
	{filters}
	{bulk}
	{card}
	cardBelow={CARDS}
/>
