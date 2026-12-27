<script lang="ts">
	// The head of a subagent that is looked into: the way back out, through
	// the ones it is under; the one before and after it; its name, its type,
	// and what it took so far.
	import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import MaximizeIcon from '@lucide/svelte/icons/maximize-2';
	import type { Session } from '#lib/api/types.js';
	import { calls, worked } from '#lib/agent-run.js';
	import { enlarge, look, type Look } from '#lib/agent-run.svelte.js';
	import { fmtDuration, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { label } from '#lib/session.js';
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import { Button } from '#lib/components/ui/button/index.js';

	let {
		session: s,
		agent,
		seen,
		whole = false,
		larger = false
	}: {
		session: Session;
		/** The subagent's id. */
		agent: string;
		seen: Look;
		/** It has the page: the way out is the chat, not the list of all. */
		whole?: boolean;
		/** Offer it the page. */
		larger?: boolean;
	} = $props();

	const { sub, run } = $derived(seen);
	const at = $derived(s.subagents.findIndex((a) => a.id === agent));
	const several = $derived(at >= 0 && s.subagents.length > 1);
	const type = $derived(run?.agent_type || sub?.agent_type || '');
	const name = $derived(sub?.description || run?.description || type || 'Subagent');
	const facts = $derived.by(() => {
		if (!run) return '';
		const n = calls(run);
		return [n ? plural(n, 'tool') : null, fmtDuration(worked(run, sub, live.now))]
			.filter(Boolean)
			.join(' · ');
	});
</script>

<div class="flex min-w-0 flex-col gap-1" data-testid="agent-head">
	<div class="flex min-w-0 items-center gap-1 text-xs text-muted-foreground">
		<nav class="flex min-w-0 flex-1 items-center gap-1" aria-label="Where this agent is">
			<button
				type="button"
				class="-ml-1 flex min-w-0 items-center gap-0.5 rounded px-1 py-0.5 hover:bg-accent/50 hover:text-foreground pointer-coarse:py-1.5"
				onclick={() => look(s.id, null)}
				data-testid="agent-out"
			>
				<ChevronLeftIcon class="size-3.5 shrink-0" />
				<span class="truncate">{whole ? label(s) : 'All agents'}</span>
			</button>
			{#each run?.above ?? [] as a (a.id)}
				<ChevronRightIcon class="size-3 shrink-0" />
				<button
					type="button"
					class="min-w-0 truncate rounded px-1 py-0.5 hover:bg-accent/50 hover:text-foreground pointer-coarse:py-1.5"
					onclick={() => look(s.id, a.id)}>{a.name}</button
				>
			{/each}
		</nav>
		{#if several}
			<span class="flex shrink-0 items-center gap-0.5 tabular-nums">
				<Button
					variant="ghost"
					size="icon-xs"
					aria-label="The agent before"
					disabled={at === 0}
					onclick={() => look(s.id, s.subagents[at - 1].id)}><ChevronLeftIcon /></Button
				>
				{at + 1} of {s.subagents.length}
				<Button
					variant="ghost"
					size="icon-xs"
					aria-label="The next agent"
					disabled={at === s.subagents.length - 1}
					onclick={() => look(s.id, s.subagents[at + 1].id)}><ChevronRightIcon /></Button
				>
			</span>
		{/if}
		{#if larger}
			<Button
				variant="ghost"
				size="icon-xs"
				aria-label="Give this agent the whole page"
				title="Give this agent the whole page"
				onclick={() => enlarge(agent)}><MaximizeIcon /></Button
			>
		{/if}
	</div>
	<div class="flex min-w-0 items-center gap-2">
		<Mark turn={seen.works ? 'working' : 'rest'} running={seen.works} />
		<h3 class="min-w-0 truncate font-semibold {whole ? 'text-base' : 'text-sm'}" title={name}>
			{name}
		</h3>
		{#if type && type !== name}<span
				class="max-w-[40%] shrink-0 truncate rounded border border-task/40 bg-task/10 px-1.5 text-xs text-task"
				>{type}</span
			>{/if}
		<span class="ml-auto shrink-0 text-xs text-muted-foreground tabular-nums">{facts}</span>
	</div>
</div>
