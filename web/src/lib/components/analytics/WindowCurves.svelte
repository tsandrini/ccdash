<script lang="ts">
	// A weekly limit's windows laid over one another by how far into the
	// window they were: each closed one faint, their median with the middle
	// half as a band, the open one on top. Says at a glance whether this
	// week runs ahead of the usual.
	import {
		Area,
		Axis,
		Chart,
		Circle,
		Highlight,
		Rule,
		Spline,
		Svg,
		Text,
		Tooltip
	} from 'layerchart';
	import type { LimitWindow } from '#lib/api/types.js';
	import { COLOR, niceTicks, pct } from '#lib/charts.js';
	import { band, valueAt } from '#lib/limits.js';
	import Tip from '../charts/Tip.svelte';

	let {
		windows,
		windowMs,
		now,
		height = 190
	}: {
		/** The windows that ran their length, and the open one. */
		windows: LimitWindow[];
		windowMs: number;
		now: number;
		height?: number;
	} = $props();

	const DAY = 86_400_000;
	const PAD = { top: 8, right: 40, bottom: 22, left: 40 };

	const open = $derived(windows.find((w) => w.open) ?? null);
	const past = $derived(windows.filter((w) => !w.open));
	const rows = $derived(band(past, windowMs));
	const elapsed = $derived(open ? Math.min(windowMs, now - open.start) : 0);
	const openCurve = $derived(
		open
			? [...open.curve.filter(([t]) => t <= elapsed), [elapsed, open.peak] as [number, number]]
			: []
	);
	const xTicks = $derived(
		Array.from({ length: Math.floor(windowMs / DAY) + 1 }, (_, d) => d * DAY)
	);
	const yTicks = niceTicks(0, 100, 4);
	const day = (t: number) => `day ${(t / DAY + 1).toFixed(t % DAY ? 1 : 0)}`;
</script>

<div style:height="{height}px" class="text-xs">
	<Chart
		data={rows}
		x="at"
		xDomain={[0, windowMs]}
		y="median"
		yDomain={[0, 100]}
		padding={PAD}
		tooltipContext={{ mode: 'bisect-x' }}
	>
		{#snippet children({ context })}
			{@const x = (t: number) => context.xScale(t) as number}
			{@const y = (v: number) => context.yScale(v) as number}
			<Svg>
				<Axis
					placement="left"
					ticks={yTicks}
					format={(v: number) => `${v}%`}
					grid={{ class: 'stroke-border' }}
					tickMarks={false}
					rule={false}
				/>
				<Axis
					placement="bottom"
					ticks={xTicks}
					format={(t: number) => `${t / DAY}d`}
					tickMarks={false}
					rule={false}
				/>
				<Rule y={100} class="stroke-muted-foreground" />
				{#each past as w (w.start)}
					<Spline
						data={w.curve}
						x={(p: [number, number]) => p[0]}
						y={(p: [number, number]) => p[1]}
						stroke={COLOR.neutral}
						strokeWidth={1}
						class="opacity-25"
					/>
				{/each}
				{#if rows.length}
					<Area data={rows} x="at" y0="q1" y1="q3" fill={COLOR.neutral} fillOpacity={0.15} />
					<Spline
						data={rows}
						x="at"
						y="median"
						stroke="var(--foreground)"
						strokeWidth={1.5}
						class="[stroke-dasharray:5_4]"
					/>
				{/if}
				{#if open}
					<Spline
						data={openCurve}
						x={(p: [number, number]) => p[0]}
						y={(p: [number, number]) => p[1]}
						stroke={COLOR.working}
						strokeWidth={2.5}
						class="[stroke-linecap:round] [stroke-linejoin:round]"
					/>
					<Circle cx={x(elapsed)} cy={y(Math.min(open.peak, 100))} r={4} fill={COLOR.working} />
					<Text
						x={x(elapsed) + 7}
						y={y(Math.min(open.peak, 100)) + 4}
						value={pct(open.peak)}
						class="fill-foreground"
					/>
				{/if}
				{#if rows.length}
					<Highlight axis="x" lines={{ class: 'stroke-border' }} />
				{/if}
			</Svg>
			{#if rows.length}
				<Tooltip.Root {context}>
					{#snippet children({ data: r })}
						<Tip
							lines={[
								day(r.at),
								open && r.at <= elapsed && `This week ${pct(valueAt(open, r.at))}`,
								`Usual ${pct(r.median)}`,
								`Middle half ${Math.round(r.q1)}–${pct(r.q3)}`
							]}
						/>
					{/snippet}
				</Tooltip.Root>
			{/if}
		{/snippet}
	</Chart>
</div>
