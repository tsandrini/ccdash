<script lang="ts">
	// Worktrees: how many were made and how they ended, how long one
	// lives, where they are made, and which are open the longest. From the
	// hub's log of the machines' reports: a worktree that travels counts
	// once, and how one ended is read off the last thing said of it.
	import type { Analytics, WorktreeBucket } from '#lib/api/types.js';
	import { bucketEdges, bucketHeader, bucketName, bucketUnit, columns } from '#lib/analytics.js';
	import { COLOR, fmtCount, spansHosts, type SortColumn } from '#lib/charts.js';
	import { fmtDuration, fmtFullDate, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { rangeState } from '#lib/range.svelte.js';
	import { worktreeHref } from '#lib/worktrees.js';
	import Columns from '../charts/Columns.svelte';
	import Figure from '../charts/Figure.svelte';
	import Note from '../charts/Note.svelte';
	import Pair from '../charts/Pair.svelte';
	import SortableTable from '../charts/SortableTable.svelte';
	import StatTile from '../charts/StatTile.svelte';
	import Tiles from '../charts/Tiles.svelte';

	let { data }: { data: Analytics } = $props();

	const LIFE_LABELS = ['<1h', '1–6h', '6–24h', '1–3d', '3–7d', '>7d'];
	const NONE: WorktreeBucket = { made: 0, landed: 0, dropped: 0, unused: 0, open: 0 };

	const brush = (from: number, to: number) =>
		rangeState.set({ kind: 'absolute', from, to: Math.min(to, rangeState.now()) });
	const w = $derived(data.worktrees);
	const unit = $derived(bucketUnit(data));
	const cols = $derived(columns(data).map((c, i) => ({ ...c, w: w.series[i] ?? NONE })));
	const edges = $derived(bucketEdges(data));
	const ended = $derived(w.landed + w.dropped + w.unused);
	const lives = $derived(
		w.lives.map((n, i) => ({ key: LIFE_LABELS[i], label: LIFE_LABELS[i], n }))
	);
	const life = (ms: unknown) => (ms === null || ms === undefined ? '–' : fmtDuration(Number(ms)));
	const repos = $derived(
		w.repos.map((r) => ({
			...r,
			repo: r.project ? `${r.workspace}/${r.project}` : r.workspace
		}))
	);
	const repoColumns: SortColumn<Record<string, unknown>>[] = [
		{ key: 'repo', label: 'Repository', text: true },
		{ key: 'made', label: 'Made' },
		{ key: 'landed', label: 'Landed' },
		{ key: 'dropped', label: 'Dropped' },
		{ key: 'unused', label: 'Never used' },
		{ key: 'open', label: 'Open' },
		{ key: 'median_life_ms', label: 'Median life', fmt: life },
		{ key: 'files', label: 'Files' }
	];
	const hostColumns: SortColumn<Record<string, unknown>>[] = [
		{ key: 'host', label: 'Host', text: true },
		{ key: 'made', label: 'Made here' },
		{ key: 'open', label: 'Copies open' }
	];
	/** The log began inside the range: what is before it is not known. */
	const partial = $derived(w.since !== null && w.since > data.since);
</script>

{#if w.since === null}
	<Note
		text="No machine has reported a worktree yet. The hub logs them from the day it first hears of one; this section fills from then on."
	/>
{:else}
	<Tiles>
		<StatTile name="Made" value={w.made} sub="{plural(w.sessions, 'session')} worked in them" />
		<StatTile
			name="Landed"
			value={w.landed}
			sub={ended ? `of ${ended} that ended` : 'none ended in this range'}
		/>
		<StatTile name="Dropped" value={w.dropped} sub="{w.unused} more were never used" />
		<StatTile name="Open" value={w.open} sub="at the end of the range" />
		<StatTile
			name="Median life"
			value={w.median_life_ms === null ? '–' : fmtDuration(w.median_life_ms)}
			sub="from made to gone"
		/>
	</Tiles>
	{#if partial}
		<Note
			text="Worktrees are logged since {fmtFullDate(
				w.since ?? 0
			)}. The ones that were there that day count as open, never as made; nothing before it is known."
		/>
	{/if}
	<Pair>
		<Figure
			title={`Made and ended per ${unit}`}
			sub="Above the line: made. Below: landed, dropped with work in them, never used"
			legend={[
				{ label: 'Made', color: COLOR.working },
				{ label: 'Landed', color: COLOR.your_turn },
				{ label: 'Dropped', color: COLOR.permission },
				{ label: 'Never used', color: COLOR.neutral }
			]}
			empty={!w.made && !ended && 'None was made or ended in this range.'}
			table={{
				headers: [bucketHeader(data), 'Made', 'Landed', 'Dropped', 'Never used'],
				rows: cols.map((d) => [
					bucketName(data, d.b.start),
					d.w.made,
					d.w.landed,
					d.w.dropped,
					d.w.unused
				])
			}}
		>
			<Columns
				data={cols}
				series={[
					{ key: 'made', label: 'Made', color: COLOR.working, value: (d) => d.w.made },
					{ key: 'landed', label: 'Landed', color: COLOR.your_turn, value: (d) => -d.w.landed },
					{
						key: 'dropped',
						label: 'Dropped',
						color: COLOR.permission,
						value: (d) => -d.w.dropped
					},
					{ key: 'unused', label: 'Never used', color: COLOR.neutral, value: (d) => -d.w.unused }
				]}
				fmtY={(v) => fmtCount(Math.abs(v))}
				height={190}
				onbrush={brush}
				{edges}
				tip={(d) => [
					`${d.w.made} made`,
					`${d.w.landed} landed · ${d.w.dropped} dropped · ${d.w.unused} never used`,
					bucketName(data, d.b.start)
				]}
			/>
		</Figure>
		<Figure
			title={`Open at the end of each ${unit}`}
			sub="Worktrees that were there, whatever they held"
			table={{
				headers: [bucketHeader(data), 'Open'],
				rows: cols.map((d) => [bucketName(data, d.b.start), d.w.open])
			}}
		>
			<Columns
				data={cols}
				series={[{ key: 'open', label: 'Open', color: COLOR.neutral, value: (d) => d.w.open }]}
				fmtY={fmtCount}
				height={190}
				onbrush={brush}
				{edges}
				tip={(d) => [`${d.w.open} open`, bucketName(data, d.b.start)]}
			/>
		</Figure>
	</Pair>
	<Pair>
		<Figure
			title="How long a worktree lives"
			sub={w.median_life_ms === null
				? 'None that was made since the log began has ended in this range'
				: `From made to gone, median ${fmtDuration(w.median_life_ms)}`}
			empty={w.median_life_ms === null && ' '}
			table={{ headers: ['Life', 'Worktrees'], rows: lives.map((b) => [b.label, b.n]) }}
		>
			<Columns
				data={lives}
				series={[{ key: 'n', label: 'Worktrees', color: COLOR.working, value: (d) => d.n }]}
				fmtY={fmtCount}
				height={170}
				tip={(d) => [plural(d.n, 'worktree'), d.label]}
			/>
		</Figure>
		<Figure
			title="Open the longest"
			sub="What is still there, the oldest first"
			empty={!w.oldest.length && 'No worktree is open.'}
		>
			<div class="overflow-x-auto">
				<table class="w-full border-collapse text-xs tabular-nums">
					<thead>
						<tr class="text-left text-muted-foreground">
							<th class="py-1 pr-3 font-normal">Worktree</th>
							<th class="py-1 pr-3 font-normal">Repository</th>
							<th class="py-1 pr-3 font-normal">On</th>
							<th class="py-1 pr-3 text-right font-normal">Open for</th>
							<th class="py-1 text-right font-normal">Holds</th>
						</tr>
					</thead>
					<tbody>
						{#each w.oldest as o (o.host + o.path)}
							<tr class="border-t">
								<td class="max-w-48 truncate py-1 pr-3">
									<a class="font-medium hover:underline" href={worktreeHref(o)}>{o.name}</a>
								</td>
								<td class="max-w-40 truncate py-1 pr-3 text-muted-foreground"
									>{o.project ?? o.workspace}</td
								>
								<td class="py-1 pr-3 text-muted-foreground">{o.hosts.join(', ')}</td>
								<td
									class="py-1 pr-3 text-right whitespace-nowrap"
									title={o.known_start
										? `Made ${fmtFullDate(o.since)}`
										: `There when the log began, ${fmtFullDate(o.since)}`}
									>{o.known_start ? '' : 'over '}{fmtDuration(Math.max(0, live.now - o.since))}</td
								>
								<td class="py-1 text-right whitespace-nowrap text-muted-foreground">
									{o.files || o.ahead
										? [
												o.files ? plural(o.files, 'file') : '',
												o.ahead ? plural(o.ahead, 'commit') : ''
											]
												.filter(Boolean)
												.join(', ')
										: 'nothing'}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		</Figure>
	</Pair>
	<Figure
		title="By repository"
		sub="Files: the most each worktree held at once, summed"
		empty={!repos.length && 'No worktree in this range.'}
	>
		<SortableTable columns={repoColumns} rows={repos} sortKey="made" />
	</Figure>
	{#if spansHosts(data) && w.hosts.length}
		<Figure title="By machine" sub="Where worktrees were made, and how many copies each holds now">
			<SortableTable columns={hostColumns} rows={w.hosts} sortKey="made" />
		</Figure>
	{/if}
{/if}
