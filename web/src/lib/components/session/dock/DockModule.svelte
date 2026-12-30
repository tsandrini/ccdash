<script lang="ts">
	// One module of the Dock.
	import type { Session } from '#lib/api/types.js';
	import Meter from '#lib/components/app/Meter.svelte';
	import CopyButton from '#lib/components/app/CopyButton.svelte';
	import { find } from '#lib/find.svelte.js';
	import { fmtBytes, fmtDuration, fmtStamp, fmtTime, known, toolName } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { plainText } from '#lib/outcome.js';
	import type { Handed } from '#lib/handed.svelte.js';
	import type { Kid } from '#lib/side-list.js';
	import { notesOf, dock, usually, type Kind } from '#lib/dock.svelte.js';
	import { tell } from '#lib/steps.js';
	import type { Convo } from '../convo.svelte.js';
	import AgentsTab from '../pane/AgentsTab.svelte';
	import ChangesTab from '../pane/ChangesTab.svelte';
	import WorktreeTab from '#lib/components/worktrees/review/WorktreeTab.svelte';
	import { layout } from '#lib/layout.svelte.js';
	import TerminalTab from '../pane/TerminalTab.svelte';
	import { pane } from '#lib/pane.svelte.js';
	import Command from './Command.svelte';
	import Commands from './Commands.svelte';
	import Files from './Files.svelte';
	import DetailsTab from '../DetailsTab.svelte';
	import ShellTab from '../ShellTab.svelte';
	import TaskList from '../TaskList.svelte';
	import Output from '../Output.svelte';

	let {
		kind,
		session: s,
		convo,
		kids,
		list = undefined,
		active = true
	}: {
		kind: Kind;
		session: Session;
		convo: Convo;
		kids: Kid[];
		/** The commands Claude left, for the terminal. */
		list?: Handed;
		active?: boolean;
	} = $props();

	const target = (tab: string) => pane.target(s.id, tab);
	// NOTE: a shell that ends out of view must not bring the terminal up
	const ontarget = (tab: string) => (to: string | null) =>
		active ? pane.show(s.id, tab, to) : pane.aim(s.id, tab, to);
	const recent = $derived(convo.exchanges.slice(-2).flatMap((e) => e.items));
	const usual = $derived(kind === 'running' ? usually(convo, s) : null);
	const ran = $derived(s.tool ? live.now - s.tool.started_at : 0);
	const notes = $derived(kind === 'notes' ? notesOf(recent) : []);
	const hits = $derived(kind === 'find' ? find.hits(convo) : []);
	const HOW = { wrote: 'Written', read: 'Read', found: 'Found' };
</script>

{#if kind === 'step' && dock.step}
	{@const t = dock.step}
	{@const told = tell(t)}
	<div class="flex flex-col gap-2">
		<div class="flex items-start gap-2">
			<h3 class="min-w-0 flex-1 text-sm font-medium">
				{told.text || toolName(t.name)}
				<span class="font-mono text-xs font-normal">{told.code ?? ''}</span>
			</h3>
			<span class="shrink-0 text-xs text-muted-foreground tabular-nums"
				>{fmtTime(t.at)}{known(t.ms) && t.ms >= 1000 ? ` · ${fmtDuration(t.ms)}` : ''}</span
			>
		</div>
		{#if t.command ?? t.summary}<div class="rounded-md bg-foreground/[0.04] px-3 py-2">
				<Command
					code={t.command ?? t.summary}
					lang={t.name === 'Bash' ? 'bash' : t.command?.startsWith('{') ? 'json' : null}
					run={t.name === 'Bash'}
					lines={10}
				/>
			</div>{/if}
		{#if t.output}
			<div class="-mx-3"><Output item={t} workspace={s.workspace} whole /></div>
			<div>
				<CopyButton text={() => plainText(t.output ?? '')} label="Copy output" />
			</div>
		{:else}<p class="text-sm text-muted-foreground">
				{t.name === 'Bash' ? 'It printed nothing.' : 'What it returned was not kept.'}
			</p>{/if}
	</div>
{:else if kind === 'find'}
	<ol class="-mx-1 flex flex-col">
		{#each hits.slice(0, 200) as h, i (h.key)}
			<li>
				<button
					type="button"
					class="block w-full rounded-md px-2 py-1.5 text-left hover:bg-foreground/[0.05] {find.n ===
					i
						? 'bg-sidebar-accent'
						: ''}"
					onclick={() => {
						find.n = i;
						void find.go(h);
					}}
				>
					<span class="flex items-baseline gap-2 text-xs text-muted-foreground"
						><span class="font-medium text-foreground/80">{h.where}</span>{#if h.times > 1}<span
								class="tabular-nums">{h.times}×</span
							>{/if}<time class="ml-auto tabular-nums">{fmtStamp(h.at)}</time></span
					>
					<span class="line-clamp-2 text-[0.8125rem] break-words"
						>{h.around[0]}<mark class="rounded-sm bg-warning/35 text-foreground">{h.around[1]}</mark
						>{h.around[2]}</span
					>
				</button>
			</li>
		{/each}
	</ol>
	{#if hits.length > 200}<p class="px-2 text-xs text-muted-foreground">
			The newest 200 of {hits.length}.
		</p>{/if}
{:else if kind === 'commands' && list}
	<Commands {list} able={false} />
	<p class="mt-2 text-xs text-muted-foreground">
		{s.host} keeps no shells for ccdash, so these are to copy; each is ticked off as you do.
	</p>
{:else if kind === 'agents'}
	<AgentsTab session={s} target={target('agents')} ontarget={ontarget('agents')} />
{:else if kind === 'running' && s.tool}
	<div class="flex flex-col gap-3 text-sm">
		<p class="font-medium break-words">{s.tool.description ?? 'A command'}</p>
		<div class="rounded-md bg-foreground/[0.04] px-3 py-2">
			<Command code={s.tool.summary} lines={10} />
		</div>
		<div class="flex items-baseline gap-2">
			<span class="text-2xl font-semibold tabular-nums">{fmtDuration(ran)}</span>
			{#if usual}<span class="text-xs text-muted-foreground"
					>of about {fmtDuration(usual)}, as it took before</span
				>{:else}<span class="text-xs text-muted-foreground"
					>the first time here: no telling how long</span
				>{/if}
		</div>
		{#if usual}<Meter
				pct={Math.min(100, (100 * ran) / usual)}
				level="neutral"
				label="progress"
			/>{/if}
		{#if s.resources}
			<dl class="grid grid-cols-3 gap-2 text-xs">
				<div>
					<dt class="text-muted-foreground">Processor</dt>
					<dd class="text-sm tabular-nums">{s.resources.cpu_pct}%</dd>
				</div>
				<div>
					<dt class="text-muted-foreground">Memory</dt>
					<dd class="text-sm tabular-nums">{fmtBytes(s.resources.mem_bytes)}</dd>
				</div>
				<div>
					<dt class="text-muted-foreground">Processes</dt>
					<dd class="text-sm tabular-nums">{s.resources.procs}</dd>
				</div>
			</dl>
			<ul class="flex flex-col gap-1 text-xs">
				{#each s.resources.top as p (p.pid)}<li class="flex gap-2">
						<span class="w-10 shrink-0 text-right tabular-nums">{Math.round(p.cpu_pct)}%</span><span
							class="min-w-0 truncate font-mono text-muted-foreground"
							title={p.cmd}>{p.cmd || p.name}</span
						>
					</li>{/each}
			</ul>
		{/if}
	</div>
{:else if kind === 'changes' && layout.now.worktree === 'review'}
	<WorktreeTab session={s} target={target('changes')} ontarget={ontarget('changes')} />
{:else if kind === 'changes'}
	<ChangesTab session={s} target={target('changes')} ontarget={ontarget('changes')} />
{:else if kind === 'tasks'}
	<TaskList tasks={s.tasks} />
{:else if kind === 'files'}
	<Files {convo} />
{:else if kind === 'notes'}
	<ul class="-mx-1 flex flex-col">
		{#each notes as n (n.slug)}
			<li>
				<button
					type="button"
					class="flex w-full items-baseline gap-2 rounded-md px-2 py-1 text-left text-sm hover:bg-foreground/[0.05]"
					onclick={() => s.workspace && notePanel.show(s.workspace, n.slug)}
					><span
						class="w-14 shrink-0 text-xs {n.how === 'wrote'
							? 'text-task'
							: 'text-muted-foreground'}">{HOW[n.how]}</span
					><span class="min-w-0 truncate">{n.title}</span></button
				>
			</li>
		{/each}
	</ul>
{:else if kind === 'terminal'}
	<TerminalTab
		session={s}
		target={target('terminal')}
		ontarget={ontarget('terminal')}
		{list}
		{active}
	/>
{:else if kind === 'ran'}
	<ShellTab {convo} />
{:else if kind === 'about'}
	<DetailsTab session={s} {convo} />
{/if}
{#if kind === 'agents' && !kids.length}<p class="text-sm text-muted-foreground">No agents.</p>{/if}
