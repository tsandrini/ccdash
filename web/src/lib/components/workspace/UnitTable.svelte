<script lang="ts">
	// Workspace › Units: every unit as a row of the panel's table, searched
	// (the words marked), filtered by state, sorted by its columns and
	// paged, with one compact chip per machine (a full state chip when the
	// bar's host filter picks one machine).
	import type { ColumnDef } from '@tanstack/table-core';
	import type { UnitState, UnitStatus, UnitView, WorkspaceHost } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import DataTable from '#lib/components/data-table/DataTable.svelte';
	import FacetFilter, { type Facet } from '#lib/components/data-table/FacetFilter.svelte';
	import { renderSnippet } from '#lib/components/ui/data-table/index.js';
	import StateChip from '#lib/components/workspace/StateChip.svelte';
	import { fmtBytes, fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { searchWords } from '#lib/match.js';
	import { cn } from '#lib/utils.js';
	import { ATTENTION, STATE, bundleOf, unitHref, unitName, worst } from '#lib/workspace.js';

	let { units, hosts }: { units: UnitView[]; hosts: WorkspaceHost[] } = $props();

	type Filter =
		'attention' | 'conflicts' | 'held' | 'failing' | 'adopt' | 'moving' | 'paused' | 'today';
	const FILTERS: { value: Filter; label: string }[] = [
		{ value: 'attention', label: 'Needs you' },
		{ value: 'conflicts', label: 'Conflicts' },
		{ value: 'held', label: 'Held' },
		{ value: 'failing', label: 'Failing' },
		{ value: 'adopt', label: 'To adopt' },
		{ value: 'moving', label: 'Moving' },
		{ value: 'paused', label: 'Paused' },
		{ value: 'today', label: 'Changed today' }
	];
	/** States in the order the State column sorts them: what needs you first. */
	const ORDER: UnitState[] = [
		'conflict',
		'held',
		'failed',
		'unadopted',
		'seeding',
		'creating',
		'merging',
		'ahead',
		'behind',
		'skipped',
		'waiting',
		'missing',
		'paused',
		'in_step'
	];
	const MOVING: UnitState[] = ['ahead', 'behind', 'merging', 'seeding', 'creating'];
	const DAY_MS = 86_400_000;

	let search = $state('');
	let sort = $state('unit');
	let page = $state(1);
	let size = $state(25);
	let hidden = $state<string[]>([]);
	let chosen = $state<string[]>([]);

	const hostNames = $derived(hosts.map((h) => h.host));
	/** The one machine the bar picked, when it did. */
	const only = $derived(hostNames.length === 1 ? hostNames[0] : null);

	type Row = {
		u: UnitView;
		name: string;
		bundle: string;
		worst: UnitState | null;
		states: { host: string; s: UnitStatus | undefined }[];
		/** The state filter's choices it is under. */
		under: Filter[];
	};
	const all = $derived<Row[]>(
		units.map((u) => {
			const states = hostNames.map((host) => ({ host, s: u.hosts[host] }));
			const narrowed: UnitView = {
				...u,
				hosts: Object.fromEntries(states.filter((x) => x.s).map((x) => [x.host, x.s!]))
			};
			const seen = states.map((x) => x.s?.state).filter((s): s is UnitState => !!s);
			const under = (
				[
					['attention', seen.some((s) => ATTENTION.includes(s))],
					['conflicts', states.some((x) => (x.s?.conflicts.length ?? 0) > 0)],
					['held', states.some((x) => x.s?.held != null)],
					['failing', seen.includes('failed')],
					['adopt', seen.includes('unadopted')],
					['moving', seen.some((s) => MOVING.includes(s))],
					['paused', u.paused],
					['today', live.now - u.at < DAY_MS]
				] as [Filter, boolean][]
			)
				.filter(([, on]) => on)
				.map(([filter]) => filter);
			return {
				u,
				name: unitName(u.unit),
				bundle: bundleOf(u.unit),
				worst: worst(narrowed),
				states,
				under
			};
		})
	);
	const rows = $derived(
		chosen.length ? all.filter((r) => chosen.some((c) => r.under.includes(c as Filter))) : all
	);
	const options = $derived(
		FILTERS.map((f): Facet => ({
			...f,
			count: all.filter((r) => r.under.includes(f.value)).length
		})).filter((f) => f.count || chosen.includes(f.value))
	);
	const words = $derived(searchWords(search));

	const textOf = (r: Row) =>
		[
			r.u.unit,
			r.u.kind,
			...r.states.flatMap((x) => (x.s ? [x.host, STATE[x.s.state].label, x.s.detail ?? ''] : []))
		].join(' ');
	const rank = (s: UnitState | null) => (s ? ORDER.indexOf(s) : ORDER.length);

	/** The chip's dot for a machine's state. */
	const dot = (s: UnitStatus | undefined) => (s ? STATE[s.state].dot : 'bg-idle opacity-50');
	const chipTitle = (host: string, s: UnitStatus | undefined) =>
		s
			? `${host}: ${STATE[s.state].label}${s.detail ? ` · ${s.detail}` : ''}`
			: `${host}: has not reported this unit`;

	const columns = $derived.by((): ColumnDef<Row>[] => [
		{
			id: 'unit',
			accessorFn: (r) => r.u.unit,
			header: 'Unit',
			cell: ({ row }) => renderSnippet(unitCell, row.original),
			enableHiding: false,
			meta: { label: 'Unit', cellClass: 'min-w-48 whitespace-normal' }
		},
		{
			id: 'kind',
			accessorFn: (r) => r.u.kind,
			header: 'Kind',
			cell: ({ row }) => renderSnippet(kindCell, row.original),
			meta: { label: 'Kind' }
		},
		{
			id: 'state',
			accessorFn: (r) => rank(only ? (r.u.hosts[only]?.state ?? null) : r.worst),
			header: 'State',
			cell: ({ row }) => renderSnippet(stateCell, row.original),
			meta: { label: 'State', title: 'What needs you first' }
		},
		...(only
			? []
			: [
					{
						id: 'machines',
						header: 'Machines',
						cell: ({ row }) => renderSnippet(machinesCell, row.original),
						enableSorting: false,
						meta: { label: 'Machines', cellClass: 'min-w-28' }
					} satisfies ColumnDef<Row>
				]),
		{
			id: 'size',
			accessorFn: (r) => r.u.size,
			header: 'Size',
			cell: ({ row }) =>
				renderSnippet(figure, { text: row.original.u.size ? fmtBytes(row.original.u.size) : '—' }),
			sortDescFirst: true,
			meta: { label: 'Size', headClass: 'text-right', cellClass: 'text-right' }
		},
		{
			id: 'version',
			accessorFn: (r) => r.u.version,
			header: 'Pushes',
			cell: ({ row }) => renderSnippet(figure, { text: String(row.original.u.version) }),
			sortDescFirst: true,
			meta: { label: 'Pushes', headClass: 'text-right', cellClass: 'text-right' }
		},
		{
			id: 'at',
			accessorFn: (r) => (r.u.version ? r.u.at : 0),
			header: 'Last push',
			cell: ({ row }) =>
				renderSnippet(figure, { text: row.original.u.version ? fmtStamp(row.original.u.at) : '—' }),
			sortDescFirst: true,
			meta: { label: 'Last push', headClass: 'text-right', cellClass: 'text-right' }
		}
	]);
</script>

{#snippet unitCell(r: Row)}
	<a href={unitHref(r.u.unit)} class="flex items-baseline gap-1 hover:underline">
		<span class="shrink-0 text-xs text-muted-foreground"
			><Highlight text="{r.bundle}/" {words} /></span
		>
		<span class="font-mono text-xs break-all"><Highlight text={r.name} {words} /></span>
		{#if r.u.paused}
			<span class="rounded bg-muted px-1 text-[10px] text-muted-foreground">paused</span>
		{/if}
	</a>
{/snippet}

{#snippet kindCell(r: Row)}
	<span class="text-xs text-muted-foreground"><Highlight text={r.u.kind} {words} /></span>
{/snippet}

{#snippet stateCell(r: Row)}
	{#if only}
		{@const s = r.u.hosts[only]}
		<StateChip
			state={s?.state ?? null}
			detail={s?.detail ?? (s ? null : 'this host has not reported the unit')}
		/>
	{:else}
		<StateChip state={r.worst} />
	{/if}
{/snippet}

{#snippet machinesCell(r: Row)}
	<div class="flex flex-wrap gap-1">
		{#each r.states as x (x.host)}
			<span
				class="inline-flex max-w-24 items-center gap-1 rounded-full border px-1.5 py-0.5 text-[10px] text-muted-foreground"
				title={chipTitle(x.host, x.s)}
			>
				<i
					class={cn(
						'inline-block size-1.5 shrink-0 rounded-full',
						dot(x.s),
						x.s && STATE[x.s.state].busy && 'animate-pulse'
					)}
					aria-hidden="true"
				></i>
				<span class="truncate"><Highlight text={x.host} {words} /></span>
			</span>
		{/each}
	</div>
{/snippet}

{#snippet figure({ text }: { text: string })}
	<span class="text-xs whitespace-nowrap text-muted-foreground tabular-nums">{text}</span>
{/snippet}

{#snippet filters()}
	<FacetFilter
		label="State"
		{options}
		bind:value={chosen}
		onchange={() => (page = 1)}
		testid="facet-unit-state"
	/>
{/snippet}

<section class="flex min-w-0 flex-col gap-2" data-testid="unit-table">
	<h2 class="text-base font-semibold">Units</h2>
	<DataTable
		name="units"
		{columns}
		{rows}
		rowId={(r) => r.u.unit}
		text={textOf}
		bind:search
		bind:sort
		bind:page
		bind:size
		bind:hidden
		label="Units"
		noun="unit"
		searchHint="Search units, states, details"
		emptyText={units.length
			? 'No unit passes the filter.'
			: 'No unit travels in this scope. Collectors report what they find at unit depth; include directories under Configuration, or widen the globs.'}
		{filters}
	/>
</section>
