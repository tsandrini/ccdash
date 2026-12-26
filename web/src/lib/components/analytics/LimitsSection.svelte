<script lang="ts">
	// Limits over the range: how often each ran out, then per weekly limit
	// what a week leaves, how the days go and this week against the usual,
	// the 5-hour windows and how high they went, and each workspace's share
	// of this week. Where a limit stands right now is the Now page's.
	import { live } from '#lib/live/store.svelte.js';
	import type { Analytics } from '#lib/api/types.js';
	import { hourly } from '#lib/analytics.js';
	import { COLOR, fmtCount, pct, shortDay } from '#lib/charts.js';
	import { fmtDate, fmtDuration, fmtStamp, fmtTime, fmtUsd, plural } from '#lib/format.js';
	import { PEAK_BINS, binPeaks, limitName, summary, windowWord } from '#lib/limits.js';
	import BarRows from '../charts/BarRows.svelte';
	import Columns from '../charts/Columns.svelte';
	import Figure from '../charts/Figure.svelte';
	import Note from '../charts/Note.svelte';
	import Pair from '../charts/Pair.svelte';
	import StatTile from '../charts/StatTile.svelte';
	import Tiles from '../charts/Tiles.svelte';
	import WeeklyLimit from './WeeklyLimit.svelte';

	let { data }: { data: Analytics } = $props();

	const DAY = 86_400_000;
	const l = $derived(data.limits);
	const weeklies = $derived(l.history.filter((h) => h.window_ms >= DAY));
	const five = $derived(l.history.find((h) => h.key === 'five_hour') ?? null);
	const fiveSummary = $derived(five ? summary(five, data.now) : null);
	/** The weekly limit whose days and hours are drawn: the account's own when there is one. */
	const detailed = $derived(weeklies.find((h) => h.key === 'seven_day')?.key ?? weeklies[0]?.key);
	const used = (key: string) =>
		(key === 'seven_day'
			? l.seven_day?.used_pct
			: l.scoped.find((sc) => sc.label === key)?.forecast?.used_pct) ?? null;

	const often = $derived(
		l.history.map((h) => {
			const s = summary(h, data.now);
			const word = windowWord(h);
			const near = `${s.near ? `; ${s.near} more passed 90%` : ''}${
				s.short ? `; ${s.short} cut short` : ''
			}`;
			return {
				name: `${limitName(h.key)} limit`,
				value: `${s.full.length} of ${plural(h.windows.length, word)}`,
				sub: s.full.length
					? `reached 100%, ${fmtDuration(s.lockedMs)} at the limit in all${near}`
					: `never reached 100%${near}`
			};
		})
	);

	const fiveLast = $derived(five?.windows.at(-1)?.last ?? null);
	/** The 5-hour limit stopped reporting well before the range ends. */
	const fiveGone = $derived(fiveLast !== null && data.until - fiveLast > 2 * DAY);
	const fiveTiles = $derived.by(() => {
		const s = fiveSummary;
		if (!five || !s?.peaks) return [];
		const activeDays = new Set(s.windows.map((w) => new Date(w.start).toDateString())).size;
		const out = [
			{
				name: 'A window peaks at',
				value: pct(s.peaks.median),
				sub:
					s.peaks.n > 1
						? `typical; 9 in 10 stay under ${pct(s.peaks.p90)}, mean ${pct(s.peaks.mean)} ± ${Math.round(s.peaks.sd)}`
						: 'the one window that ended in this range'
			},
			{
				name: 'Windows a day',
				value: (s.windows.length / Math.max(1, activeDays)).toFixed(1),
				sub: `on the ${plural(activeDays, 'day')} with any`
			}
		];
		if (fiveGone && fiveLast !== null)
			out.push({
				name: 'Last reading',
				value: fmtDate(fiveLast),
				sub: 'Claude Code has not reported the 5-hour limit since'
			});
		return out;
	});
	const fiveCols = $derived(
		(five?.windows ?? []).map((w) => ({
			key: String(w.start),
			label: hourly(data) ? fmtTime(w.start) : shortDay.format(w.start),
			w
		}))
	);
	const bins = $derived.by(() => {
		const counts = binPeaks(fiveSummary?.closed ?? []);
		return PEAK_BINS.map(([label], i) => ({ key: label, label, count: counts[i] }));
	});

	const total = $derived(l.shares.reduce((n, sh) => n + sh.cost_usd, 0));
	const shares = $derived(
		l.shares.map((sh) => ({
			label: sh.other
				? 'Other workspaces'
				: sh.workspace
					? live.wsName(sh.workspace)
					: 'Outside the workspaces',
			cost: sh.cost_usd,
			total: sh.cost_usd,
			parts: [[sh.cost_usd, COLOR.neutral]] as [number, string][]
		}))
	);
</script>

{#if l.history.length}
	<Tiles>
		{#each often as t (t.name)}
			<StatTile name={t.name} value={t.value} sub={t.sub} />
		{/each}
		<StatTile
			name="Turns a limit stopped"
			value={l.stops.length}
			sub="Claude Code ended a turn on a usage limit"
		/>
	</Tiles>
{:else}
	<Figure title="Limits" empty="No limit readings in this range." />
{/if}

{#each weeklies as h (h.key)}
	<WeeklyLimit {h} {data} used={used(h.key)} detail={h.key === detailed} />
{/each}

{#if five && fiveSummary}
	<h2 class="mt-2 text-sm font-semibold">
		5-hour limit <span class="font-normal text-muted-foreground"
			>· a window opens at your first request</span
		>
	</h2>
	{#if fiveTiles.length}
		<Tiles>
			{#each fiveTiles as t (t.name)}
				<StatTile name={t.name} value={t.value} sub={t.sub} />
			{/each}
		</Tiles>
	{/if}
	<Pair>
		<Figure
			title="5-hour windows"
			sub="The highest reading of each window in this range"
			legend={[
				{ label: 'Room left', color: COLOR.neutral },
				{ label: 'Reached 100%', color: 'var(--critical)' }
			]}
			table={{
				headers: ['Window', 'Highest', 'At 100% from'],
				rows: fiveCols.map((c) => [
					`${fmtStamp(c.w.start)} – ${fmtTime(c.w.end)}`,
					pct(c.w.peak),
					c.w.full_at ? fmtTime(c.w.full_at) : '–'
				])
			}}
		>
			<Columns
				data={fiveCols}
				series={[
					{
						key: 'room',
						label: 'Room left',
						color: COLOR.neutral,
						value: (c) => (c.w.full_at ? 0 : c.w.peak)
					},
					{
						key: 'full',
						label: 'Reached 100%',
						color: 'var(--critical)',
						value: (c) => (c.w.full_at ? c.w.peak : 0)
					}
				]}
				fmtY={(v) => `${v}%`}
				height={170}
				tip={(c) => [
					pct(c.w.peak),
					`${fmtStamp(c.w.start)} – ${fmtTime(c.w.end)}`,
					c.w.full_at !== null && `at 100% from ${fmtTime(c.w.full_at)}`
				]}
			/>
		</Figure>
		<Figure
			title="How high the windows went"
			sub={fiveSummary.peaks
				? `${plural(fiveSummary.peaks.n, 'window')}, by their highest reading`
				: 'No closed window in this range'}
			empty={!fiveSummary.peaks && ' '}
			table={{ headers: ['Highest', 'Windows'], rows: bins.map((b) => [b.label, b.count]) }}
		>
			<Columns
				data={bins}
				series={[{ key: 'count', label: 'Windows', color: COLOR.neutral, value: (b) => b.count }]}
				fmtY={fmtCount}
				height={170}
				tip={(b) => [plural(b.count, 'window'), `highest ${b.label}`]}
			/>
		</Figure>
	</Pair>
{/if}

<Figure
	title="This week by workspace"
	sub="API-equivalent cost since the 7-day window opened, a stand-in for the share of the limit"
	empty={!(total > 0) && 'No cost data this week.'}
	table={{
		headers: ['Workspace', 'Cost', 'Share'],
		rows: shares.map((r) => [r.label, fmtUsd(r.cost), pct((r.cost / total) * 100)])
	}}
>
	<BarRows
		rows={shares}
		valueText={(row) => `${pct((row.cost / total) * 100)} · ${fmtUsd(row.cost)}`}
		tip={(row) => [fmtUsd(row.cost), row.label]}
	/>
</Figure>
<Note
	text="Limits are account-wide: the workspace filter doesn't apply, except that the workspaces it leaves out share one row in &quot;This week by workspace&quot;. A reading counts when its session asked the server something since its last one, as an idle session repeats old numbers; a week cut short is a reset ahead of time or another account. Where each limit stands now is on the Now page.{l
		.scoped.length
		? ` ${l.scoped.map((sc) => sc.label).join(' and ')} readings come from /usage every 10 minutes.`
		: ''}"
/>
