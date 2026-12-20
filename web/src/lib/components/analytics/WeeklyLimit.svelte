<script lang="ts">
	// One weekly limit over the range: what a week leaves, a typical day,
	// how steady the days are, this week against the usual; each week's
	// highest reading and the weeks laid over one another; with `detail`,
	// what went on each day and at which hours.
	import type { Analytics, LimitHistory } from '#lib/api/types.js';
	import { weekly } from '#lib/analytics.js';
	import { COLOR, dayFmt, monthDay, pct, shortDay, weekdayDate } from '#lib/charts.js';
	import { fmtStamp } from '#lib/format.js';
	import {
		FULL,
		band,
		compares,
		daily,
		limitName,
		pace,
		perBucket,
		steadiness,
		summary,
		type Spread
	} from '#lib/limits.js';
	import Columns from '../charts/Columns.svelte';
	import Figure from '../charts/Figure.svelte';
	import Heatmap from '../charts/Heatmap.svelte';
	import Pair from '../charts/Pair.svelte';
	import StatTile from '../charts/StatTile.svelte';
	import Tiles from '../charts/Tiles.svelte';
	import WindowCurves from './WindowCurves.svelte';

	let {
		h,
		data,
		used,
		detail = false
	}: {
		h: LimitHistory;
		data: Analytics;
		/** The live reading, when there is one. */
		used: number | null;
		detail?: boolean;
	} = $props();

	const DAY = 86_400_000;
	const name = $derived(limitName(h.key));
	const s = $derived(summary(h, data.now));
	const d = $derived(daily(h, data.since, data.until));
	const p = $derived(pace(h, data.now, used ?? undefined));
	const one = (v: number) => `${v.toFixed(1)}%`;
	const half = (sp: Spread) => `${Math.round(sp.q1)}–${pct(sp.q3)}`;
	const days = (ms: number) => `${(ms / DAY).toFixed(1)} days`;

	const tiles = $derived.by(() => {
		const out: { name: string; value: string; sub: string }[] = [];
		if (s.left)
			out.push({
				name: 'Left at the reset',
				value: pct(s.left.median),
				sub:
					s.left.n > 1
						? `typical week; middle half ${half(s.left)}, σ ${Math.round(s.left.sd)} over ${s.left.n} weeks`
						: 'the one week that ended in this range'
			});
		if (d?.active)
			out.push({
				name: 'A typical day',
				value: one(d.active.median),
				sub: `on a day you use it${d.active.n > 1 ? `; mean ${one(d.active.mean)} ± ${d.active.sd.toFixed(1)}` : ''}${
					d.busiest ? `, busiest ${one(d.busiest[1])} on ${weekdayDate.format(d.busiest[0])}` : ''
				}`
			});
		if (d?.variation != null && d.active && d.busiest)
			out.push({
				name: 'Steady or spiky',
				value: steadiness(d.variation),
				sub: `the busiest day was ${(d.busiest[1] / d.active.median).toFixed(1)}× a typical one; ${d.idle} of ${d.whole} days idle`
			});
		if (p) {
			const ahead = Math.round(p.used - p.usual.median);
			out.push({
				name: 'This week against the usual',
				value: ahead === 0 ? 'as usual' : `${ahead > 0 ? '+' : '−'}${Math.abs(ahead)} points`,
				sub: `${pct(p.used)} after ${days(p.elapsed)}; past weeks were at ${pct(p.usual.median)} by then (middle half ${half(p.usual)})`
			});
			out.push({
				name: 'By the reset, as usual',
				value: p.ends.median >= FULL ? 'full' : `≈ ${pct(p.ends.median)}`,
				sub: `if the rest of the week goes like the weeks before did from here (middle half ${half(p.ends)})`
			});
		}
		return out;
	});

	const columns = $derived(
		h.windows.map((w) => ({
			key: String(w.start),
			label: shortDay.format(w.start),
			w,
			short: w.end - w.start < h.window_ms / 2 && !w.open
		}))
	);
	const legend = [
		{ label: 'Room left', color: COLOR.neutral },
		{ label: 'Reached 100%', color: 'var(--critical)' },
		{ label: 'This week', color: COLOR.working }
	];
	const weekTip = (c: (typeof columns)[number]) => [
		pct(c.w.peak),
		`${monthDay.format(c.w.start)} – ${monthDay.format(c.w.end - 1)}${c.short ? ', cut short by an early reset' : ''}`,
		c.w.full_at
			? `at 100% from ${fmtStamp(c.w.full_at)}`
			: c.w.open
				? 'still open'
				: `${pct(100 - c.w.peak)} left`
	];

	const curves = $derived(s.windows.filter((w) => w.open || compares(w, h.window_ms)));
	const bandRows = $derived(
		band(
			curves.filter((w) => !w.open),
			h.window_ms,
			DAY
		)
	);

	const spentCols = $derived.by(() => {
		if (!d) return [];
		if (weekly(data)) {
			const starts = data.buckets.map((b) => b.start);
			const sums = perBucket(d.days, starts, data.bucket_ms);
			return starts.map((ts, i) => ({
				key: String(ts),
				label: shortDay.format(ts),
				ts,
				v: sums[i]
			}));
		}
		return d.days.map(([ts, v]) => ({
			key: String(ts),
			label: d.days.length > 10 ? shortDay.format(ts) : dayFmt.format(ts),
			ts,
			v
		}));
	});
</script>

<h2 class="mt-2 text-sm font-semibold">
	{name} limit <span class="font-normal text-muted-foreground">· weekly</span>
</h2>
{#if tiles.length}
	<Tiles>
		{#each tiles as t (t.name)}
			<StatTile name={t.name} value={t.value} sub={t.sub} />
		{/each}
	</Tiles>
{/if}
<Pair>
	<Figure
		title="Each week"
		sub="The highest reading of every week in this range"
		{legend}
		table={{
			headers: ['Week', 'Highest', 'Left', 'At 100% from'],
			rows: columns.map((c) => [
				`${monthDay.format(c.w.start)} – ${monthDay.format(c.w.end - 1)}${c.short ? ' (cut short)' : ''}`,
				pct(c.w.peak),
				c.w.open ? 'open' : pct(Math.max(0, 100 - c.w.peak)),
				c.w.full_at ? fmtStamp(c.w.full_at) : '–'
			])
		}}
	>
		<Columns
			data={columns}
			series={[
				{
					key: 'room',
					label: 'Room left',
					color: COLOR.neutral,
					value: (c) => (c.w.open || c.w.full_at ? 0 : c.w.peak)
				},
				{
					key: 'full',
					label: 'Reached 100%',
					color: 'var(--critical)',
					value: (c) => (c.w.full_at ? c.w.peak : 0)
				},
				{
					key: 'open',
					label: 'This week',
					color: COLOR.working,
					value: (c) => (c.w.open && !c.w.full_at ? c.w.peak : 0)
				}
			]}
			fmtY={(v) => `${v}%`}
			height={170}
			tip={weekTip}
		/>
	</Figure>
	<Figure
		title="Weeks compared"
		sub={p
			? `This week ${pct(p.used)} after ${days(p.elapsed)}; the weeks before were at ${pct(p.usual.median)} by then`
			: 'Each week by how far into it, with the median of the weeks before'}
		legend={[
			{ label: 'This week', color: COLOR.working, line: true },
			{ label: 'Median, middle half shaded', color: 'var(--foreground)', line: true },
			{ label: 'Each week before', color: COLOR.neutral, line: true }
		]}
		empty={curves.length < 2 && 'Not enough weeks in this range to compare.'}
		table={{
			headers: ['Day', 'Usual', 'Middle half'],
			rows: bandRows.map((r) => [
				`${r.at / DAY}d`,
				pct(r.median),
				`${Math.round(r.q1)}–${pct(r.q3)}`
			])
		}}
	>
		<WindowCurves windows={curves} windowMs={h.window_ms} now={data.now} />
	</Figure>
</Pair>
{#if detail && d}
	<Pair>
		<Figure
			title={weekly(data) ? 'Spent each week' : 'Spent each day'}
			sub={d.active
				? `Points of the ${name} limit; ${one(d.active.median)} on a typical day you use it, ${d.idle} idle days`
				: `Points of the ${name} limit`}
			table={{
				headers: [weekly(data) ? 'Week' : 'Day', 'Spent'],
				rows: spentCols.map((c) => [weekdayDate.format(c.ts), one(c.v)])
			}}
		>
			<Columns
				data={spentCols}
				series={[{ key: 'v', label: 'Spent', color: COLOR.neutral, value: (c) => c.v }]}
				fmtY={(v) => `${v}%`}
				height={170}
				tip={(c) => [`${one(c.v)} of the limit`, weekdayDate.format(c.ts)]}
			/>
		</Figure>
		<Figure
			title="When you spend it"
			sub={`Points of the ${name} limit by weekday and hour, in this range`}
		>
			<Heatmap matrix={h.spent?.heatmap ?? []} fmt={(n) => `${n.toFixed(1)}% of the limit`} />
		</Figure>
	</Pair>
{/if}
