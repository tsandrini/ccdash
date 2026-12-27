<script lang="ts">
	// What a subagent was told, what it did, what it came back with; again
	// for every further message to it. It is no chat: nobody but Claude
	// talks to it, so there are no bubbles and no field to write in. What is
	// over is folded, so the answer is what is read first.
	import ArrowDownRightIcon from '@lucide/svelte/icons/arrow-down-right';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import CornerUpLeftIcon from '@lucide/svelte/icons/corner-up-left';
	import type { AgentRound, Session } from '#lib/api/types.js';
	import { opening, outcome, took } from '#lib/agent-run.js';
	import { agentHref, follow, type Look } from '#lib/agent-run.svelte.js';
	import { parts } from '#lib/chat-parts.js';
	import { fmtDuration, fmtTime, plural, toolLabel, toolTitle } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import AgentCards from './AgentCards.svelte';
	import Prose from './Prose.svelte';
	import Steps from './Steps.svelte';

	let {
		session: s,
		agent,
		seen
	}: {
		session: Session;
		/** The subagent's id. */
		agent: string;
		seen: Look;
	} = $props();

	const { sub, run, works } = $derived(seen);
	const rounds = $derived(run?.rounds ?? []);
	/** The ones it started that still work: the done ones are among its steps. */
	const under = $derived(s.subagents.filter((a) => a.parent === agent && a.ended_at === null));
</script>

{#snippet told(round: AgentRound, i: number)}
	<details class="group/told" data-testid="agent-told">
		<summary
			class="flex cursor-pointer items-center gap-1.5 text-xs text-muted-foreground select-none hover:text-foreground pointer-coarse:py-1 [&::-webkit-details-marker]:hidden"
		>
			<ArrowDownRightIcon class="size-3.5 shrink-0 text-task" />
			<span class="shrink-0 font-medium">{i ? 'Told again' : 'Task'}</span>
			<span class="min-w-0 flex-1 truncate group-open/told:invisible"
				>{opening(round.told_html)}</span
			>
			<ChevronDownIcon class="size-3.5 shrink-0 transition-transform group-open/told:rotate-180" />
		</summary>
		<div class="mt-1.5 border-l-2 border-task/40 pl-3">
			<Prose html={round.told_html} />
		</div>
	</details>
{/snippet}

{#snippet now()}
	{#each under as a (a.id)}
		<a
			href={agentHref(s.id, a.id)}
			onclick={(e) => follow(e, s.id, a.id)}
			class="flex items-center gap-2 rounded-md border px-2.5 py-1.5 text-xs hover:bg-accent/40"
		>
			<Mark turn="working" running small />
			<span class="min-w-0 flex-1 truncate font-medium">{a.description || a.agent_type}</span>
			<span class="shrink-0 text-muted-foreground tabular-nums"
				>{plural(a.tools, 'tool')} · {fmtDuration(live.now - a.started_at)}</span
			>
		</a>
	{/each}
	<p class="flex min-w-0 items-center gap-2 px-1 text-xs" data-testid="agent-now">
		<Mark turn="working" running small />
		<span class="min-w-0 flex-1 truncate" title={sub?.tool ? toolLabel(sub.tool) : undefined}
			>{sub?.tool ? toolTitle(sub.tool) : 'Thinking'}</span
		>
		{#if sub?.tool}<span class="shrink-0 text-muted-foreground tabular-nums"
				>{fmtDuration(live.now - sub.tool.started_at)}</span
			>{/if}
	</p>
{/snippet}

{#snippet result(round: AgentRound, end: 'answer' | 'silent' | 'stopped')}
	<section class="flex flex-col gap-1" data-testid="agent-result">
		<h4 class="flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
			<CornerUpLeftIcon class="size-3.5 text-task" />
			Result
			{#if round.ended_at !== null}<span class="ml-auto font-normal tabular-nums"
					>{fmtTime(round.ended_at)}</span
				>{/if}
		</h4>
		{#if end === 'answer'}
			<div class="rounded-lg border bg-background px-3 py-2">
				<Prose html={round.result_html ?? ''} />
			</div>
		{:else}
			<p class="text-sm text-muted-foreground">
				{end === 'silent'
					? 'It was done without a word.'
					: sub
						? 'It was stopped before it was done.'
						: 'The hub saw no answer from it.'}
			</p>
		{/if}
	</section>
{/snippet}

{#if run}
	<div class="flex flex-col gap-4" data-testid="agent-run">
		{#each rounds as round, i (i)}
			{@const last = i === rounds.length - 1}
			{@const goes = last && works}
			{@const end = outcome(round, last, works)}
			{@const work = parts(round.items, round.omitted, () => null)}
			{@const newest = work.findLastIndex((p) => p.kind !== 'agents')}
			{#if i}<hr />{/if}
			{#if round.told_html}{@render told(round, i)}{/if}
			{#if work.length || goes}
				<section class="flex flex-col gap-1.5">
					<h4 class="flex items-center text-xs font-medium text-muted-foreground">
						Work
						<span class="ml-auto font-normal tabular-nums"
							>{fmtDuration(took(run, i, sub, live.now))}</span
						>
					</h4>
					{#each work as part, n (part.key)}
						{#if part.kind === 'steps'}
							<Steps items={part.items} omitted={part.omitted} open={goes && n === newest} />
						{:else if part.kind === 'agents'}
							<AgentCards items={part.items} session={s.id} />
						{/if}
					{/each}
					{#if goes}{@render now()}{/if}
				</section>
			{/if}
			{#if end !== 'open' && (end !== 'stopped' || seen.fresh)}{@render result(round, end)}{/if}
		{/each}
	</div>
{:else if works && seen.missing}
	{@render now()}
{:else}
	<p class="py-4 text-center text-sm text-muted-foreground">
		{#if seen.missing}
			The hub has nothing of what this agent did: it ran before the hub kept that, or longer ago
			than texts are kept.
		{:else if seen.error}
			{seen.error}
		{:else}
			Loading…
		{/if}
	</p>
{/if}
