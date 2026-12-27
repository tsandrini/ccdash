<script lang="ts">
	// What runs under a session, a line each with what it does; its name is
	// the way into it.
	import { follow } from '#lib/agent-run.svelte.js';
	import { fmtDuration, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import type { Kid } from '#lib/side-list.js';

	let { kids }: { kids: Kid[] } = $props();
</script>

<ul class="flex flex-col gap-1 text-xs">
	{#each kids as k (k.id)}
		<li class="flex items-center gap-2" style="padding-left:{k.depth * 1.125}rem">
			<Mark turn={k.turn} running={k.turn !== 'rest'} small />
			<a
				class="max-w-[60%] shrink-0 truncate hover:underline"
				title={k.title}
				href={k.href}
				onclick={(e) => k.agent && follow(e, k.session, k.id)}>{k.title}</a
			>
			<span class="min-w-0 flex-1 truncate text-muted-foreground">{k.line}</span>
			<span class="shrink-0 text-muted-foreground tabular-nums">
				{#if k.tools}{plural(k.tools, 'tool')} ·
				{/if}{fmtDuration((k.ended ?? live.now) - k.started)}
			</span>
		</li>
	{/each}
</ul>
