<script lang="ts">
	// The reports in the panel's table: a row per report that still reads
	// as the overview it was (the title, its one line, and while searching
	// the passage of the abstract that matched), with where it belongs, when
	// it was made and how often sessions recalled it; its size, machine and
	// version on request. Searched over titles, summaries and abstracts (the
	// words marked), filtered by workspace, project and period, the archived
	// ones on a switch, sorted by its columns and paged.
	import type { ColumnDef } from '@tanstack/table-core';
	import type { ReportCard } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import DataTable from '#lib/components/data-table/DataTable.svelte';
	import FacetFilter from '#lib/components/data-table/FacetFilter.svelte';
	import StatusBadge from '#lib/components/notes/StatusBadge.svelte';
	import { renderSnippet } from '#lib/components/ui/data-table/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { fmtBytes, fmtFullDate, fmtStamp, fmtTime } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { folded, passage, searchWords } from '#lib/match.js';
	import { dayKey, dayName, line, reportHref } from '#lib/notes.js';
	import {
		PERIODS,
		choices,
		madeAt,
		midnight,
		periodOf,
		projectKey,
		publishedAt,
		readable,
		whereOf,
		type Period
	} from '#lib/reports.js';
	import { cn } from '#lib/utils.js';

	/** The statuses the archived switch shows. */
	const RETIRED = ['archived', 'superseded'];

	let {
		reports,
		loading = false,
		search = $bindable(''),
		sort = $bindable('-made'),
		page = $bindable(1),
		size = $bindable(25),
		workspaces = $bindable([]),
		projects = $bindable([]),
		periods = $bindable([]),
		archived = $bindable(false),
		hidden = $bindable([]),
		oneProject = false,
		emptyText
	}: {
		/** Every report, archived ones too: the switch decides. */
		reports: ReportCard[];
		loading?: boolean;
		search?: string;
		sort?: string;
		page?: number;
		size?: number;
		/** The workspaces, projects (`projectKey`) and periods picked; none picks all. */
		workspaces?: string[];
		projects?: string[];
		periods?: string[];
		/** The archived reports are listed too. */
		archived?: boolean;
		/** The ids of the columns not shown. */
		hidden?: string[];
		/** The reports are one project's: no project column or filter. */
		oneProject?: boolean;
		/** What a table with no report at all says, where the default does not fit. */
		emptyText?: string;
	} = $props();

	type Row = {
		r: ReportCard;
		key: string;
		where: string;
		project: string;
		made: number;
		published: number;
		period: Period;
		/** The abstract as plain text. */
		abstract: string;
	};

	// NOTE: a day, not the clock: the rows are built again at midnight, not every second
	const today = $derived(midnight(live.now));
	const several = $derived(new Set(reports.map((r) => r.workspace)).size > 1);
	const retired = $derived(reports.filter((r) => RETIRED.includes(r.status)).length);
	const all = $derived<Row[]>(
		reports
			.filter((r) => archived || !RETIRED.includes(r.status))
			.map((r) => {
				const key = `${r.workspace}/${r.slug}`;
				const made = madeAt(r);
				return {
					r,
					key,
					where: whereOf(r, several),
					project: projectKey(r),
					made,
					published: publishedAt(r),
					period: periodOf(made, today),
					abstract: readable(r.body)
				};
			})
	);
	const rows = $derived(
		all.filter(
			(row) =>
				(!workspaces.length || workspaces.includes(row.r.workspace)) &&
				(!projects.length || projects.includes(row.project)) &&
				(!periods.length || periods.includes(row.period))
		)
	);

	/** A project's name in its filter, from its key; the workspace's too
	 * while several are listed. */
	const projectLabel = (key: string) => {
		const [ws, project] = [key.slice(0, key.indexOf('/')), key.slice(key.indexOf('/') + 1)];
		const name = project || 'No project';
		return several && workspaces.length !== 1 ? `${ws} / ${name}` : name;
	};
	const workspaceOptions = $derived(choices(all, (row) => row.r.workspace, String, workspaces));
	const projectOptions = $derived(
		choices(
			// NOTE: within the workspaces picked, so the list stays short
			all.filter((row) => !workspaces.length || workspaces.includes(row.r.workspace)),
			(row) => row.project,
			projectLabel,
			projects
		)
	);
	const periodOptions = $derived(
		choices(
			all,
			(row) => row.period,
			(value) => PERIODS.find(([p]) => p === value)?.[1] ?? value,
			periods,
			PERIODS.map(([p]) => p)
		)
	);
	const words = $derived(searchWords(search));

	/** What a row shows without its abstract. */
	const seen = (row: Row) => [row.r.title, line(row.r), row.where, row.r.slug].join(' ');
	const textOf = (row: Row) => `${seen(row)} ${row.r.host ?? ''} ${row.abstract}`;
	/** The stretch of the abstract with the searched words the row does not
	 * show otherwise; none while every word is in sight. */
	const passageOf = (row: Row) => {
		if (!words.length) return null;
		const shown = folded(seen(row));
		const missing = words.filter((word) => !shown.includes(word));
		return missing.length ? passage(row.abstract, missing) : null;
	};
	/** A day as a person says it: Today, Yesterday, a weekday's date, a
	 * year's date once it is another year. */
	const dayOf = (ts: number) =>
		new Date(ts).getFullYear() === new Date(today).getFullYear()
			? dayName(ts, today)
			: fmtFullDate(ts);
	/** Made on another day than published: an older file brought in later. */
	const imported = (row: Row) => dayKey(row.made) !== dayKey(row.published);

	const right = { headClass: 'text-right', cellClass: 'text-right' };
	const columns: ColumnDef<Row>[] = [
		{
			id: 'title',
			accessorFn: (row) => row.r.title.toLowerCase(),
			header: 'Report',
			cell: ({ row }) => renderSnippet(titleCell, row.original),
			enableHiding: false,
			meta: { label: 'Report', cellClass: 'min-w-72 whitespace-normal' }
		},
		{
			id: 'where',
			accessorFn: (row) => row.where.toLowerCase(),
			header: 'Project',
			cell: ({ row }) => renderSnippet(whereCell, row.original),
			meta: {
				label: 'Project',
				title: 'The project the report was published from; none for one of the whole workspace'
			}
		},
		{
			id: 'made',
			accessorFn: (row) => row.made,
			header: 'Made',
			cell: ({ row }) => renderSnippet(madeCell, row.original),
			sortDescFirst: true,
			meta: {
				label: 'Made',
				title:
					'When it was published, or the day its publisher named for an older file brought in later',
				...right
			}
		},
		{
			id: 'recalls',
			accessorFn: (row) => row.r.recalls,
			header: 'Recalled',
			cell: ({ row }) => renderSnippet(countCell, { n: row.original.r.recalls, unit: '×' }),
			sortDescFirst: true,
			meta: { label: 'Recalled', title: 'How often sessions read it back with recall', ...right }
		},
		{
			id: 'size',
			accessorFn: (row) => row.r.bytes ?? 0,
			header: 'Size',
			cell: ({ row }) => renderSnippet(sizeCell, row.original),
			sortDescFirst: true,
			meta: { label: 'Size', title: 'The HTML file, pictures included', ...right }
		},
		{
			id: 'host',
			accessorFn: (row) => row.r.host ?? '',
			header: 'Machine',
			cell: ({ row }) => renderSnippet(hostCell, row.original),
			meta: { label: 'Machine', title: 'The machine it was published from' }
		},
		{
			id: 'version',
			accessorFn: (row) => row.r.version,
			header: 'Version',
			cell: ({ row }) => renderSnippet(countCell, { n: row.original.r.version, unit: '' }),
			sortDescFirst: true,
			meta: { label: 'Version', title: 'How many times it was published', ...right }
		}
	];
</script>

{#snippet titleCell(row: Row)}
	{@const passage = passageOf(row)}
	<a href={reportHref(row.r.workspace, row.r.slug)} class="group flex min-w-0 flex-col gap-0.5">
		<span class="flex flex-wrap items-center gap-x-2">
			<span class="font-medium group-hover:underline"><Highlight text={row.r.title} {words} /></span
			>
			<StatusBadge note={row.r} />
		</span>
		{#if line(row.r)}
			<span class="line-clamp-2 text-xs text-muted-foreground"
				><Highlight text={line(row.r)} {words} /></span
			>
		{/if}
		{#if passage}
			<span
				class="line-clamp-2 border-l-2 border-warning/50 pl-2 text-xs text-muted-foreground"
				data-testid="report-passage"
				title="From the abstract"><Highlight text={passage} {words} /></span
			>
		{/if}
	</a>
{/snippet}

{#snippet whereCell(row: Row)}
	{#if row.where}
		<span class="text-xs whitespace-nowrap text-muted-foreground"
			><Highlight text={row.where} {words} /></span
		>
	{:else}
		<span class="text-xs text-muted-foreground/60">—</span>
	{/if}
{/snippet}

{#snippet madeCell(row: Row)}
	<span
		class="flex flex-col text-xs whitespace-nowrap tabular-nums"
		title="published {fmtStamp(row.published)}"
	>
		<span>{dayOf(row.made)}</span>
		<span class="text-muted-foreground">
			{imported(row) ? `published ${dayOf(row.published)}` : fmtTime(row.published)}
		</span>
	</span>
{/snippet}

{#snippet countCell({ n, unit }: { n: number; unit: string })}
	<span class="text-xs text-muted-foreground tabular-nums">{n ? `${n}${unit}` : '—'}</span>
{/snippet}

{#snippet sizeCell(row: Row)}
	<span class="text-xs whitespace-nowrap text-muted-foreground tabular-nums"
		>{row.r.bytes ? fmtBytes(row.r.bytes) : '—'}</span
	>
{/snippet}

{#snippet hostCell(row: Row)}
	<span class="text-xs whitespace-nowrap text-muted-foreground"
		>{#if row.r.host}<Highlight text={row.r.host} {words} />{:else}—{/if}</span
	>
{/snippet}

{#snippet card(row: Row)}
	<div class="flex min-w-0 flex-col gap-1">
		{@render titleCell(row)}
		<span class="flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
			{#if row.where}<span><Highlight text={row.where} {words} /></span>{/if}
			{#if row.r.recalls}<span class="tabular-nums">recalled {row.r.recalls}×</span>{/if}
			<span class="ml-auto tabular-nums" title="published {fmtStamp(row.published)}"
				>{dayOf(row.made)}{imported(row)
					? ` · published ${dayOf(row.published)}`
					: `, ${fmtTime(row.published)}`}</span
			>
		</span>
	</div>
{/snippet}

{#snippet filters()}
	{#if workspaceOptions.length > 1 || workspaces.length}
		<FacetFilter
			label="Workspace"
			options={workspaceOptions}
			bind:value={workspaces}
			onchange={() => (page = 1)}
			testid="facet-report-workspace"
		/>
	{/if}
	{#if !oneProject}
		<FacetFilter
			label="Project"
			options={projectOptions}
			bind:value={projects}
			onchange={() => (page = 1)}
			testid="facet-report-project"
		/>
	{/if}
	<FacetFilter
		label="When"
		options={periodOptions}
		bind:value={periods}
		onchange={() => (page = 1)}
		testid="facet-report-period"
	/>
	<label
		class={cn(
			// NOTE: the look of a FacetFilter's button, a switch where its list opens
			'inline-flex h-8 cursor-pointer items-center gap-2 rounded-[min(var(--radius-md),12px)] border border-dashed border-border bg-background px-2.5 text-[0.8rem] font-medium whitespace-nowrap select-none hover:bg-muted dark:border-input dark:bg-input/30 dark:hover:bg-input/50',
			archived && 'border-solid border-primary/50 dark:border-primary/50'
		)}
		data-testid="reports-archived"
	>
		<Switch
			size="sm"
			bind:checked={() => archived, (on) => ((archived = on), (page = 1))}
			aria-label="List the archived reports too"
		/>
		Archived
		{#if retired}<span class="text-xs text-muted-foreground tabular-nums">{retired}</span>{/if}
	</label>
{/snippet}

<DataTable
	columns={oneProject ? columns.filter((column) => column.id !== 'where') : columns}
	{rows}
	rowId={(row) => row.key}
	text={textOf}
	bind:search
	bind:sort
	bind:page
	bind:size
	bind:hidden
	{loading}
	label="Reports"
	noun="report"
	searchHint="Search titles, summaries, abstracts"
	emptyText={all.length
		? 'No report passes the filters.'
		: retired && !archived
			? 'Every report here is archived: switch Archived on to list them.'
			: (emptyText ??
				'No reports yet. A session publishes one with the ccdash:report skill (report_publish).')}
	rowClass={(row) => row.r.status !== 'active' && 'opacity-60'}
	{filters}
	{card}
	cardBelow={720}
/>
