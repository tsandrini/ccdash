<script lang="ts">
	// The figures of a project's card and of a workspace's own strip: open
	// issues by priority, what is in progress, and the rest in words.
	import type { CardFacts } from '#lib/project-card.js';

	let { facts }: { facts: CardFacts } = $props();
</script>

<div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
	<span
		><strong class="tabular-nums">{facts.open}</strong> open{#if facts.high}
			· <span class="text-permission">{facts.high} high</span>{/if}{#if facts.low}
			· <span class="text-muted-foreground">{facts.low} low</span>{/if}</span
	>
	{#if facts.inProgress}<span class="text-working">{facts.inProgress} in progress</span>{/if}
	{#each facts.others as f (f)}<span class="text-muted-foreground">{f}</span>{/each}
</div>
