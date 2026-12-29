<script lang="ts">
	// Projects: a sortable table per project, and time and cost charts.
	import type { Analytics } from '#lib/api/types.js';
	import {
		COLOR,
		compact,
		fmtCpu,
		fmtTokens,
		STATES,
		stateLegend,
		type SortColumn
	} from '#lib/charts.js';
	import { fmtDuration, fmtUsd, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { namedUses } from '#lib/project-use.js';
	import { ACTIVITY } from '#lib/session.js';
	import BarRows from '../charts/BarRows.svelte';
	import Figure from '../charts/Figure.svelte';
	import Note from '../charts/Note.svelte';
	import Pair from '../charts/Pair.svelte';
	import SortableTable from '../charts/SortableTable.svelte';

	let { data }: { data: Analytics } = $props();

	type Row = {
		project: string;
		sessions: number;
		working: number;
		waiting: number;
		permission_ms: number;
		your_turn_ms: number;
		parked: number;
		prompts: number;
		cost: number;
		added: number;
		removed: number;
		lines: number;
		tools: number;
		failures: number;
		compactions: number;
		tokens: number;
		cpu: number;
	};

	const rows = $derived(
		namedUses(data.projects, (id) => live.wsName(id))
			.map((p): Row => ({
				project: p.label,
				sessions: p.sessions,
				working: p.working_ms,
				waiting: p.permission_ms + p.your_turn_ms,
				permission_ms: p.permission_ms,
				your_turn_ms: p.your_turn_ms,
				parked: p.parked_ms,
				prompts: p.prompts,
				cost: p.cost_usd,
				added: p.lines_added,
				removed: p.lines_removed,
				lines: p.lines_added + p.lines_removed,
				tools: p.tools,
				failures: p.tool_failures,
				compactions: p.compactions,
				tokens: p.tokens,
				cpu: p.cpu_secs
			}))
			.filter((r) => r.working || r.waiting || r.prompts || r.cost || r.tools)
	);
	const columns = $derived.by(() => {
		const cols: SortColumn<Record<string, unknown>>[] = [
			{ key: 'project', label: 'Project', text: true },
			{ key: 'working', label: 'Working', fmt: (v) => fmtDuration(Number(v)) },
			{ key: 'waiting', label: 'Waited', fmt: (v) => fmtDuration(Number(v)) },
			{ key: 'parked', label: 'Parked', fmt: (v) => fmtDuration(Number(v)) },
			{ key: 'prompts', label: 'Prompts' },
			{ key: 'cost', label: 'Cost', fmt: (v) => fmtUsd(Number(v)) },
			{
				key: 'lines',
				label: 'Lines',
				fmt: (_, r) => `+${compact.format(Number(r.added))} −${compact.format(Number(r.removed))}`
			},
			{
				key: 'tools',
				label: 'Tool calls',
				fmt: (v, r) => (r.failures ? `${v} (${r.failures} failed)` : String(v))
			},
			{ key: 'compactions', label: 'Compactions' },
			{ key: 'sessions', label: 'Sessions' }
		];
		if (data.telemetry)
			cols.push({ key: 'tokens', label: 'Tokens', fmt: (v) => fmtTokens(Number(v)) });
		cols.push({ key: 'cpu', label: 'CPU', fmt: (v) => fmtCpu(Number(v)) });
		return cols;
	});
	const top = (key: 'working' | 'cost') =>
		[...rows]
			.sort((a, b) => b[key] - a[key])
			.filter((r) => r[key] > 0)
			.slice(0, 8);
	const timeRows = $derived(
		top('working').map((r) => ({
			...r,
			label: r.project,
			total: r.working + r.waiting,
			parts: [
				[r.working, COLOR.working],
				[r.permission_ms, COLOR.permission],
				[r.your_turn_ms, COLOR.your_turn]
			] as [number, string][]
		}))
	);
	const costRows = $derived(
		top('cost').map((r) => ({
			...r,
			label: r.project,
			total: r.cost,
			parts: [[r.cost, COLOR.neutral]] as [number, string][]
		}))
	);
</script>

{#if !rows.length}
	<p class="text-sm text-muted-foreground">No project activity in this range.</p>
{:else}
	<Figure
		title="Projects"
		sub="By the project a session counts under; select a column to sort by it"
	>
		<SortableTable
			{columns}
			rows={rows as unknown as Record<string, unknown>[]}
			sortKey="working"
		/>
	</Figure>
	<Pair>
		<Figure title="Time by project" sub="Working and waiting on you" legend={stateLegend(STATES)}>
			<BarRows
				rows={timeRows}
				valueText={(row) => fmtDuration(row.total)}
				tip={(row, value, part) => [
					fmtDuration(value),
					`${ACTIVITY[STATES[part]].label} · ${row.label}`
				]}
			/>
		</Figure>
		<Figure
			title="Cost by project"
			sub="API-equivalent, from statusline totals"
			empty={!costRows.length && 'No cost data in this range.'}
		>
			<BarRows
				rows={costRows}
				valueText={(row) => fmtUsd(row.cost)}
				tip={(row) => [fmtUsd(row.cost), row.label, plural(row.prompts, 'prompt')]}
			/>
		</Figure>
	</Pair>
	<Note
		text="Waited counts waits on you only; parked time (no reply within an hour, or closed without one) has its own column."
	/>
{/if}
