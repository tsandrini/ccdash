<script lang="ts">
	// What a shell does: a command runs in it, or it sits at its prompt
	// since a time.
	import Highlight from '#lib/components/app/Highlight.svelte';
	import type { Shell } from '#lib/api/types.js';
	import { fmtDuration } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';

	let {
		shell,
		host,
		words = []
	}: {
		shell: Shell;
		host: string;
		/** A search's words, marked. */
		words?: string[];
	} = $props();
</script>

<span class="flex min-w-0 items-center gap-1.5 text-xs" data-testid="shell-state">
	{#if shell.doing.is === 'running'}
		<span class="font-medium text-working">Running</span>
		<span class="truncate font-mono" title={shell.doing.command}
			><Highlight text={shell.doing.command} {words} /></span
		>
	{:else if shell.doing.is === 'idle'}
		<span class="whitespace-nowrap text-muted-foreground tabular-nums"
			>Idle {fmtDuration(Math.max(0, live.now - shell.doing.since))}</span
		>
	{:else}
		<span
			class="truncate font-mono text-muted-foreground"
			title="{host} does not say whether it is idle"
			><Highlight text={shell.command} {words} /></span
		>
	{/if}
</span>
