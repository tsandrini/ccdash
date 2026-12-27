<script lang="ts">
	// A subagent that is done, in the chat of the session it worked for: its
	// name, what it took and what it came back with, and the way into it.
	import ArrowRightIcon from '@lucide/svelte/icons/arrow-right';
	import type { Item } from '#lib/api/types.js';
	import { agentHref, follow } from '#lib/agent-run.svelte.js';
	import { fmtDuration, known, plural } from '#lib/format.js';
	import Prose from './Prose.svelte';

	let {
		item,
		session
	}: {
		item: Extract<Item, { kind: 'subagent' }>;
		/** The id of the session whose chat this is. */
		session: string;
	} = $props();

	const facts = $derived(
		[
			known(item.tools) ? plural(item.tools, 'tool call') : null,
			known(item.ms) ? fmtDuration(item.ms) : null
		]
			.filter(Boolean)
			.join(' · ')
	);
</script>

<details class="rounded-md border bg-muted/40 text-sm" data-testid="agent-card">
	<summary class="flex cursor-pointer flex-wrap items-center gap-2 px-2.5 py-1.5 select-none">
		<span class="rounded bg-muted px-1.5 text-xs">{item.agent_type || 'Subagent'}</span>
		<span>{item.description || 'finished'}</span>
		<span class="text-xs text-muted-foreground">{facts}</span>
	</summary>
	<div class="flex flex-col items-start gap-2 px-2.5 pb-2">
		{#if item.html}<div class="w-full min-w-0"><Prose html={item.html} /></div>
		{:else}<p class="text-xs text-muted-foreground">No final message.</p>{/if}
		{#if item.agent}
			{@const agent = item.agent}
			<a
				href={agentHref(session, agent)}
				onclick={(e) => follow(e, session, agent)}
				class="inline-flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground hover:underline"
				>Its task and work <ArrowRightIcon class="size-3" /></a
			>
		{/if}
	</div>
</details>
