<script lang="ts">
	// The reports in the panel's table, a page at a time from the hub: a row
	// per report that still reads as the overview it was (the title, its one
	// line, and while searching the passage of the abstract that matched),
	// with where it belongs, when it was made and how often sessions
	// recalled it; its size, machine and version on request. Searched over
	// titles, summaries and abstracts (the words marked), filtered by
	// workspace, project and when they were made, the archived ones on a
	// switch. The Reports page and a project's Reports tab are both this.
	import type { ColumnDef } from '@tanstack/table-core';
	import { fetchReports } from '#lib/api/index.js';
	import type { ReportCard } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import DataTable from '#lib/components/data-table/DataTable.svelte';
	import FacetFilter from '#lib/components/data-table/FacetFilter.svelte';
	import StatusBadge from '#lib/components/notes/StatusBadge.svelte';
	import TimeRangePicker from '#lib/components/time-range/TimeRangePicker.svelte';
	import { renderSnippet } from '#lib/components/ui/data-table/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { fmtBytes, fmtFullDate, fmtStamp, fmtTime } from '#lib/format.js';
	import { facetOptions, orderQuery, pageQuery } from '#lib/list.js';
	import { live } from '#lib/live/store.svelte.js';
	import { folded, searchWords } from '#lib/match.js';
	import { dayKey, dayName, line, reportHref } from '#lib/notes.js';
	import { Paged } from '#lib/paged.svelte.js';
	import { dayStart } from '#lib/range.js';
	import { publishedAt, readable, whereOf, type ReportsView } from '#lib/reports.js';
	import { deviceZone, rangeOf, rangeQuery } from '#lib/time-range.js';
	import { cn } from '#lib/utils.js';

	/** What the hub sorts by, the columns' ids. */
	const ORDERS = ['title', 'project', 'made', 'recalls', 'bytes', 'host', 'version'];
	const LISTED = 'active,stale';
	/** The statuses the archived switch adds. */
	const RETIRED = ['archived', 'superseded'];

	let {
		view = $bindable(),
		workspace,
		project,
		emptyText = 'No reports yet. A session publishes one with the ccdash:report skill (report_publish).'
	}: {
		/** What the table shows; the page keeps it. */
		view: ReportsView;
		/** The workspaces there are to list, comma-separated; none is all of them. */
		workspace?: string;
		/** One project of the one workspace: no project column or filter. */
		project?: string;
		/** What a table with no report at all says. */
		emptyText?: string;
	} = $props();

	const scoped = $derived(workspace ? workspace.split(',') : null);
	// NOTE: what was picked before the bar's scope left it out is not in effect, nor shown
	const workspaces = $derived(view.ws.filter((ws) => !scoped || scoped.includes(ws)));
	const asked = $derived(workspaces.length ? workspaces : scoped);
	const projects = $derived(
		view.project.filter((key) => !asked || asked.includes(key.slice(0, key.indexOf('/'))))
	);

	const list = new Paged({
		read: () => ({
			...pageQuery(view.page, view.size),
			...orderQuery(view.sort, ORDERS),
			q: view.q.trim() || undefined,
			workspace: asked?.join(','),
			project: project ? `${workspace}/${project}` : projects.join(',') || undefined,
			status: view.archived ? [LISTED, ...RETIRED].join(',') : LISTED,
			...rangeQuery(rangeOf(view)),
			// NOTE: a day its publisher named starts at this device's midnight
			tz: deviceZone()
		}),
		fetch: fetchReports,
		key: (r) => `${r.workspace}/${r.slug}`,
		needs: 'notes:read',
		notes: true
	});

	const counted = $derived(
		(list.answer?.workspaces ?? []).filter((c) => !scoped || scoped.includes(c.value))
	);
	/** Reports of more than one workspace are listed: a row names its own. */
	const several = $derived(
		(asked ? counted.filter((c) => asked.includes(c.value)) : counted).length > 1
	);
	const retired = $derived(
		(list.answer?.statuses ?? [])
			.filter((c) => RETIRED.includes(c.value))
			.reduce((sum, c) => sum + c.count, 0)
	);
	const filtered = $derived(
		Boolean(workspaces.length || projects.length || view.from || view.q.trim())
	);

	/** A project's name in its filter; the workspace's too while several are listed. */
	const projectLabel = (key: string) => {
		const [ws, name] = [key.slice(0, key.indexOf('/')), key.slice(key.indexOf('/') + 1)];
		return several ? `${ws} / ${name || 'No project'}` : name || 'No project';
	};
	const workspaceOptions = $derived(facetOptions(counted, workspaces));
	const projectOptions = $derived(
		facetOptions(list.answer?.projects ?? [], projects, projectLabel)
	);
	const words = $derived(searchWords(view.q));

	const where = (r: ReportCard) => whereOf({ ...r, workspace: live.wsName(r.workspace) }, several);
	/** What the search found in the abstract; none while the row shows every word itself. */
	const passageOf = (r: ReportCard) => {
		if (!r.passage || !words.length) return null;
		const shown = folded([r.title, line(r)].join(' '));
		return words.every((word) => shown.includes(word)) ? null : readable(r.passage);
	};
	// NOTE: a day, not the clock: the rows are drawn again at midnight, not every second
	const today = $derived(dayStart(live.now));
	/** A day as a person says it: Today, Yesterday, a weekday's date, a
	 * year's date once it is another year. */
	const dayOf = (ts: number) =>
		new Date(ts).getFullYear() === new Date(today).getFullYear()
			? dayName(ts, today)
			: fmtFullDate(ts);
	/** Made on another day than published: an older file brought in later. */
	const imported = (r: ReportCard) => dayKey(r.made_at) !== dayKey(publishedAt(r));
	const rewind = () => (view.page = 1);

	const right = { headClass: 'text-right', cellClass: 'text-right' };
	const columns: ColumnDef<ReportCard>[] = [
		{
			id: 'title',
			accessorFn: (r) => r.title,
			header: 'Report',
			cell: ({ row }) => renderSnippet(titleCell, row.original),
			enableHiding: false,
			meta: { label: 'Report', cellClass: 'min-w-72 whitespace-normal' }
		},
		{
			id: 'project',
			accessorFn: where,
			header: 'Project',
			cell: ({ row }) => renderSnippet(whereCell, row.original),
			meta: {
				label: 'Project',
				title: 'The project the report was published from; none for one of the whole workspace'
			}
		},
		{
			id: 'made',
			accessorFn: (r) => r.made_at,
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
			accessorFn: (r) => r.recalls,
			header: 'Recalled',
			cell: ({ row }) => renderSnippet(countCell, { n: row.original.recalls, unit: '×' }),
			sortDescFirst: true,
			meta: { label: 'Recalled', title: 'How often sessions read it back with recall', ...right }
		},
		{
			id: 'bytes',
			accessorFn: (r) => r.bytes,
			header: 'Size',
			cell: ({ row }) => renderSnippet(sizeCell, row.original),
			sortDescFirst: true,
			meta: { label: 'Size', title: 'The HTML file, pictures included', ...right }
		},
		{
			id: 'host',
			accessorFn: (r) => r.host ?? '',
			header: 'Machine',
			cell: ({ row }) => renderSnippet(hostCell, row.original),
			meta: { label: 'Machine', title: 'The machine it was published from' }
		},
		{
			id: 'version',
			accessorFn: (r) => r.version,
			header: 'Version',
			cell: ({ row }) => renderSnippet(countCell, { n: row.original.version, unit: '' }),
			sortDescFirst: true,
			meta: { label: 'Version', title: 'How many times it was published', ...right }
		}
	];
</script>

{#snippet titleCell(r: ReportCard)}
	{@const passage = passageOf(r)}
	<a href={reportHref(r.workspace, r.slug)} class="group flex min-w-0 flex-col gap-0.5">
		<span class="flex flex-wrap items-center gap-x-2">
			<span class="font-medium group-hover:underline"><Highlight text={r.title} {words} /></span>
			<StatusBadge note={r} />
		</span>
		{#if line(r)}
			<span class="line-clamp-2 text-xs text-muted-foreground"
				><Highlight text={line(r)} {words} /></span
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

{#snippet whereCell(r: ReportCard)}
	{@const place = where(r)}
	{#if place}
		<span class="text-xs whitespace-nowrap text-muted-foreground"
			><Highlight text={place} {words} /></span
		>
	{:else}
		<span class="text-xs text-muted-foreground/60">—</span>
	{/if}
{/snippet}

{#snippet madeCell(r: ReportCard)}
	<span
		class="flex flex-col text-xs whitespace-nowrap tabular-nums"
		title="published {fmtStamp(publishedAt(r))}"
	>
		<span>{dayOf(r.made_at)}</span>
		<span class="text-muted-foreground">
			{imported(r) ? `published ${dayOf(publishedAt(r))}` : fmtTime(publishedAt(r))}
		</span>
	</span>
{/snippet}

{#snippet countCell({ n, unit }: { n: number; unit: string })}
	<span class="text-xs text-muted-foreground tabular-nums">{n ? `${n}${unit}` : '—'}</span>
{/snippet}

{#snippet sizeCell(r: ReportCard)}
	<span class="text-xs whitespace-nowrap text-muted-foreground tabular-nums"
		>{r.bytes ? fmtBytes(r.bytes) : '—'}</span
	>
{/snippet}

{#snippet hostCell(r: ReportCard)}
	<span class="text-xs whitespace-nowrap text-muted-foreground"
		>{#if r.host}<Highlight text={r.host} {words} />{:else}—{/if}</span
	>
{/snippet}

{#snippet card(r: ReportCard)}
	{@const place = where(r)}
	<div class="flex min-w-0 flex-col gap-1">
		{@render titleCell(r)}
		<span class="flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
			{#if place}<span><Highlight text={place} {words} /></span>{/if}
			{#if r.recalls}<span class="tabular-nums">recalled {r.recalls}×</span>{/if}
			<span class="ml-auto tabular-nums" title="published {fmtStamp(publishedAt(r))}"
				>{dayOf(r.made_at)}{imported(r)
					? ` · published ${dayOf(publishedAt(r))}`
					: `, ${fmtTime(publishedAt(r))}`}</span
			>
		</span>
	</div>
{/snippet}

{#snippet filters()}
	{#if workspaceOptions.length > 1}
		<FacetFilter
			label="Workspace"
			options={workspaceOptions}
			bind:value={() => workspaces, (picked) => (view.ws = picked)}
			onchange={rewind}
			testid="facet-report-workspace"
		/>
	{/if}
	{#if !project}
		<FacetFilter
			label="Project"
			options={projectOptions}
			bind:value={() => projects, (picked) => (view.project = picked)}
			onchange={rewind}
			testid="facet-report-project"
		/>
	{/if}
	<TimeRangePicker
		bind:from={view.from}
		bind:to={view.to}
		label="Made any time"
		title="When the reports were made"
		onchange={rewind}
	/>
	<label
		class={cn(
			// NOTE: the look of a FacetFilter's button, a switch where its list opens
			'inline-flex h-8 cursor-pointer items-center gap-2 rounded-[min(var(--radius-md),12px)] border border-dashed border-border bg-background px-2.5 text-[0.8rem] font-medium whitespace-nowrap select-none hover:bg-muted dark:border-input dark:bg-input/30 dark:hover:bg-input/50',
			view.archived && 'border-solid border-primary/50 dark:border-primary/50'
		)}
		data-testid="reports-archived"
	>
		<Switch
			size="sm"
			bind:checked={() => view.archived, (on) => ((view.archived = on), rewind())}
			aria-label="List the archived reports too"
		/>
		Archived
		{#if retired}<span class="text-xs text-muted-foreground tabular-nums">{retired}</span>{/if}
	</label>
{/snippet}

<section class="flex min-w-0 flex-col gap-3" data-testid="reports">
	{#if list.error}
		<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
			{list.error}
		</p>
	{/if}
	<DataTable
		name="reports"
		columns={project ? columns.filter((column) => column.id !== 'project') : columns}
		rows={list.items}
		total={list.total}
		offset={list.answer?.offset}
		rowId={(r) => `${r.workspace}/${r.slug}`}
		bind:search={view.q}
		bind:sort={view.sort}
		bind:page={view.page}
		bind:size={view.size}
		bind:hidden={view.cols}
		loading={!list.answer && !list.error}
		busy={list.loading}
		label="Reports"
		noun="report"
		searchHint="Search titles, summaries, abstracts"
		emptyText={!list.answer
			? 'The hub did not list the reports: see above.'
			: filtered
				? 'No report passes the filters.'
				: retired && !view.archived
					? 'Every report here is archived: switch Archived on to list them.'
					: emptyText}
		rowClass={(r) => r.status !== 'active' && 'opacity-60'}
		{filters}
		{card}
		cardBelow={720}
	/>
</section>
