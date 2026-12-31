<script lang="ts">
	// Facts (where it runs leads there), the current turn and its files,
	// tasks, agents, processes (with the last hour's CPU and memory), the
	// claim, and the session's totals.
	import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { showWorktree } from '#lib/api/index.js';
	import type { Session } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import CopyButton from '#lib/components/app/CopyButton.svelte';
	import { fmtBytes, fmtDuration, fmtStamp, fmtUsd, known, place } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';
	import { claimPaths } from '#lib/session.js';
	import { told } from '#lib/told.svelte.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { worktreeHref } from '#lib/worktrees.js';
	import ResourceChart from './ResourceChart.svelte';
	import { under } from '#lib/side-rows.js';
	import SubagentList from './SubagentList.svelte';
	import TaskList from './TaskList.svelte';
	import type { Convo } from './convo.svelte.js';

	let { session: s, convo }: { session: Session; convo: Convo } = $props();

	const kids = $derived(under(s, live.list));
	const tasksDone = $derived(s.tasks.filter((t) => t.status === 'completed').length);
	const stats = $derived(convo.stats);

	const store = useWorktrees();
	/** The worktree it runs in, when it runs in one. */
	const worktree = $derived(
		store.copies.find(
			(c) => c.host === s.host && (s.cwd === c.path || s.cwd.startsWith(`${c.path}/`))
		)
	);
	const notes = $derived(access.can('notes:read'));
	const workspaceHref = $derived(s.workspace && notes ? projectHref(s.workspace) : undefined);
	const ofProject = $derived(
		s.workspace && s.project && notes ? projectHref(s.workspace, s.project) : undefined
	);
	/** What is known of its directory: the worktree, else the project or workspace it is of. */
	const directoryHref = $derived(
		worktree
			? worktreeHref(worktree)
			: s.project && place(s.cwd) === s.project
				? ofProject
				: workspaceHref
	);
	const showable = $derived(
		worktree && live.features(s.host).folder && access.can('worktrees:manage')
	);

	async function openFolder() {
		if (!worktree) return;
		try {
			told.say((await showWorktree(worktree.host, worktree.path)).message);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else told.say((e as Error).message, true);
		}
	}

	type Row = [string, string | number | null | undefined];
	const rows = (list: Row[]) => list.filter(([, v]) => known(v) && v !== '');
	const facts = $derived(
		rows([
			['Model', s.model],
			['Effort', s.effort],
			['Permission mode', s.permission_mode],
			['Context', known(s.context_pct) ? `${Math.round(s.context_pct)}%` : null],
			['Cost', s.cost_usd ? `${fmtUsd(s.cost_usd)} (API-equivalent)` : null],
			['Lines', known(s.lines_added) ? `+${s.lines_added} −${s.lines_removed ?? 0}` : null],
			['Kind', s.kind === 'background' ? `background (${s.short_id})` : 'interactive'],
			['Window', s.window ? `niri #${s.window.id}` : null],
			['Started', `${fmtStamp(s.started_at)} (${fmtDuration(live.now - s.started_at)} ago)`],
			['Session id', s.id]
		])
	);
</script>

{#snippet dl(list: Row[])}
	<dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
		{#each rows(list) as [k, v] (k)}
			<dt class="text-muted-foreground">{k}</dt>
			<dd class="min-w-0 break-words">{v}</dd>
		{/each}
	</dl>
{/snippet}

{#snippet link(text: string, href?: string)}
	{#if href}
		<a
			class="min-w-0 break-words underline decoration-foreground/30 underline-offset-2 hover:decoration-foreground"
			{href}>{text}</a
		>
	{:else}<span class="min-w-0 break-words">{text}</span>{/if}
{/snippet}

{#snippet at(name: string, text: string, href?: string)}
	<dt class="text-muted-foreground">{name}</dt>
	<dd class="min-w-0">{@render link(text, href)}</dd>
{/snippet}

<div class="flex flex-col gap-5">
	<section>
		<h3 class="mb-1 text-sm font-semibold">Where it runs</h3>
		<dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm" data-testid="where-it-runs">
			{#if s.workspace}{@render at('Workspace', live.wsName(s.workspace), workspaceHref)}{/if}
			{#if s.project}{@render at('Project', s.project, ofProject)}{/if}
			{@render at('Host', s.host, `/machines/${encodeURIComponent(s.host)}`)}
			<dt class="text-muted-foreground">Directory</dt>
			<dd class="flex min-w-0 items-start gap-1">
				{@render link(s.cwd, directoryHref)}
				<span class="-my-0.5 flex shrink-0">
					{#if showable}
						<Button
							variant="ghost"
							size="icon-xs"
							aria-label="Open the folder on {s.host}"
							title="Open the folder on {s.host}"
							onclick={openFolder}><FolderOpenIcon /></Button
						>
					{/if}
					<CopyButton text={() => s.cwd} what="Copy the path" />
				</span>
			</dd>
		</dl>
	</section>
	{#if s.waiting_for}
		<section>
			<h3 class="mb-1 text-sm font-semibold">Waiting for</h3>
			<p class="font-mono text-sm">{s.waiting_for}</p>
		</section>
	{/if}
	{#if s.turn}
		{@const t = s.turn}
		<section>
			<h3 class="mb-1 text-sm font-semibold">{t.ended_at ? 'Last turn' : 'Current turn'}</h3>
			{@render dl([
				['Started', fmtStamp(t.started_at)],
				[
					'Duration',
					t.ended_at
						? fmtDuration(t.ended_at - t.started_at)
						: `${fmtDuration(live.now - t.started_at)} so far`
				],
				['Tool calls', `${t.tools}${t.failures ? ` (${t.failures} failed)` : ''}`],
				['Subagent tool calls', t.subagent_tools || null]
			])}
			{#if t.files.length}
				<h4 class="mt-2 mb-1 text-xs text-muted-foreground">Files edited ({t.files.length})</h4>
				<ul class="font-mono text-xs">
					{#each t.files as f (f)}<li class="break-all">{f}</li>{/each}
				</ul>
			{/if}
		</section>
	{/if}
	{#if s.claim}
		<section>
			<h3 class="mb-1 text-sm font-semibold">Working on</h3>
			{@render dl([
				['What', s.claim.what],
				['Paths', claimPaths(s).join(', ') || null],
				['Since', fmtStamp(s.claim.since)],
				['Lapses', s.claim.until ? fmtStamp(s.claim.until) : null]
			])}
		</section>
	{/if}
	{#if kids.length}
		<section>
			<h3 class="mb-1 text-sm font-semibold">Agents ({kids.length})</h3>
			<SubagentList {kids} />
		</section>
	{/if}
	{#if s.tasks.length}
		<section>
			<h3 class="mb-1 text-sm font-semibold">Tasks ({tasksDone}/{s.tasks.length} done)</h3>
			<TaskList tasks={s.tasks} />
		</section>
	{/if}
	{#if s.resources}
		{@const r = s.resources}
		<section class="flex flex-col gap-2">
			<h3 class="text-sm font-semibold">Processes</h3>
			{@render dl([
				['CPU', `${r.cpu_pct}% of one core`],
				['Memory', fmtBytes(r.mem_bytes)],
				['Processes', r.procs]
			])}
			<table class="w-full text-xs">
				<thead class="text-left text-muted-foreground">
					<tr
						><th class="py-1 font-normal">Process</th><th class="font-normal">CPU</th><th
							class="font-normal">Memory</th
						><th class="font-normal">Running</th></tr
					>
				</thead>
				<tbody>
					{#each r.top as p (p.pid)}
						<tr class="border-t align-top">
							<td class="max-w-0 py-1 pr-2">
								<strong>{p.name}</strong>
								{#if p.cmd}<div class="truncate font-mono text-muted-foreground" title={p.cmd}>
										{p.cmd}
									</div>{/if}
							</td>
							<td class="pr-2 tabular-nums">{p.cpu_pct}%</td>
							<td class="pr-2 tabular-nums">{fmtBytes(p.mem_bytes)}</td>
							<td class="tabular-nums">{fmtDuration(live.now - p.started_at)}</td>
						</tr>
					{/each}
				</tbody>
			</table>
			{#if convo.resources && convo.resources.length > 1}
				<div class="grid gap-3 sm:grid-cols-2">
					<ResourceChart
						title="CPU, last hour"
						sub="Average per minute, % of one core"
						points={convo.resources.map(([ts, cpu]) => ({ ts, v: cpu }))}
						max={100}
						format={(v) => `${Math.round(v)}%`}
					/>
					<ResourceChart
						title="Memory, last hour"
						sub="Peak per minute (PSS)"
						points={convo.resources.map(([ts, , mem]) => ({ ts, v: mem }))}
						format={fmtBytes}
					/>
				</div>
			{/if}
		</section>
	{/if}
	{#if stats}
		<section>
			<h3 class="mb-1 text-sm font-semibold">Session totals</h3>
			{@render dl([
				['Prompts', stats.prompts],
				['Tool calls', `${stats.tools}${stats.failures ? ` (${stats.failures} failed)` : ''}`],
				['Files edited', stats.files],
				['Subagents run', stats.subagents || null],
				['Compactions', stats.compactions || null],
				['Working', fmtDuration(stats.working_ms)],
				['Waited on you', fmtDuration(stats.permission_ms + stats.your_turn_ms)],
				['Parked', stats.parked_ms ? fmtDuration(stats.parked_ms) : null]
			])}
		</section>
	{/if}
	<section>
		<h3 class="mb-1 text-sm font-semibold">Session</h3>
		{@render dl(facts)}
	</section>
</div>
