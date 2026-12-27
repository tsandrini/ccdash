<script lang="ts">
	// The subagents that finished between two of Claude's messages: a card
	// for one, and for more a single one that opens to a card each.
	import type { Item } from '#lib/api/types.js';
	import { fmtDuration, known, plural } from '#lib/format.js';
	import AgentCard from './AgentCard.svelte';

	let {
		items,
		session
	}: {
		items: Item[];
		/** The id of the session whose chat this is. */
		session: string;
	} = $props();

	const agents = $derived(items.filter((i) => i.kind === 'subagent'));
	const names = $derived(agents.map((a) => a.description || a.agent_type || 'Subagent'));
	/** From when the first started to when the last was done. */
	const took = $derived(
		Math.max(...agents.map((a) => a.at)) - Math.min(...agents.map((a) => a.at - (a.ms ?? 0)))
	);
	const tools = $derived(agents.reduce((n, a) => n + (a.tools ?? 0), 0));
	const facts = $derived(
		[
			tools ? plural(tools, 'tool call') : null,
			agents.some((a) => known(a.ms)) ? fmtDuration(took) : null
		]
			.filter(Boolean)
			.join(' · ')
	);
</script>

{#if agents.length === 1}
	<AgentCard item={agents[0]} {session} />
{:else}
	<details class="rounded-md border bg-muted/40 text-sm" data-testid="agent-cards">
		<summary class="flex cursor-pointer items-center gap-2 px-2.5 py-1.5 select-none">
			<span class="shrink-0 font-medium">{agents.length} agents done</span>
			<span class="min-w-0 flex-1 truncate text-xs text-muted-foreground" title={names.join('\n')}
				>{names.join(', ')}</span
			>
			<span class="shrink-0 text-xs text-muted-foreground tabular-nums">{facts}</span>
		</summary>
		<div class="flex flex-col gap-1.5 px-2.5 pt-1 pb-2.5">
			{#each agents as a (a.id)}<AgentCard item={a} {session} />{/each}
		</div>
	</details>
{/if}
