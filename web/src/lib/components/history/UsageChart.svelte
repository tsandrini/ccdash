<script lang="ts">
	// The account's limits over the range: the highest reading per bucket.
	// A plan need not have both (verified Ultra has no 5-hour one), so a
	// limit with no reading here is left out.
	import type { History } from '#lib/api/types.js';
	import { COLOR, dayFmt, pct, timeTicks } from '#lib/charts.js';
	import { fmtDuration, fmtTime } from '#lib/format.js';
	import { limitName } from '#lib/limits.js';
	import Figure from '../charts/Figure.svelte';
	import TimeLines from '../charts/TimeLines.svelte';

	let { data, onbrush }: { data: History; onbrush: (from: number, to: number) => void } = $props();

	const LIMITS = [
		{ key: 'five_hour', color: COLOR.tools },
		{ key: 'seven_day', color: COLOR.working }
	] as const;

	const series = $derived(
		LIMITS.map(({ key, color }) => ({
			key,
			color,
			label: `${limitName(key)} limit`,
			points: data.usage.flatMap((p): [number, number][] => {
				const used = p[key];
				return used === null ? [] : [[p.ts, used]];
			})
		})).filter((s) => s.points.length)
	);
	const only = $derived(series.length === 1 ? series[0] : null);
	const byTs = $derived(Object.fromEntries(data.usage.map((p) => [p.ts, p])));
	const daily = $derived(timeTicks(data.since, data.until, 600).daily);
	const when = (ts: number) => `${daily ? `${dayFmt.format(ts)} ` : ''}${fmtTime(ts)}`;
	const reading = (ts: number, key: (typeof LIMITS)[number]['key']) => {
		const used = byTs[ts]?.[key] ?? null;
		return used === null ? null : pct(used);
	};
</script>

<Figure
	title={only ? `${only.label} used` : 'Usage limits'}
	sub="Highest reading per {fmtDuration(data.bucket_ms)}"
	legend={only ? [] : series.map(({ label, color }) => ({ label, color, line: true }))}
	empty={!series.length && 'No limit readings in this range.'}
	table={{
		headers: ['Time', ...series.map((s) => s.label)],
		rows: data.usage.map((p) => [when(p.ts), ...series.map((s) => reading(p.ts, s.key) ?? '–')])
	}}
>
	<TimeLines
		series={series.map((s) => ({ ...s, area: s === only }))}
		since={data.since}
		until={data.until}
		max={100}
		fmt={pct}
		height={160}
		endLabel={only !== null}
		tip={(ts) =>
			only
				? [reading(ts, only.key), `${only.label} · ${when(ts)}`]
				: [
						...series.map((s) => {
							const used = reading(ts, s.key);
							return used && `${s.label} ${used}`;
						}),
						when(ts)
					]}
		{onbrush}
	/>
</Figure>
