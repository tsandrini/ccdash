<script lang="ts">
	// What runs under a session, subagents and the sessions it started
	// alike: what still goes is listed, what is done is one line to open.
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { ago, type Kid } from '#lib/side-list.js';
	import Mark from './Mark.svelte';
	import Said, { type Find } from './Said.svelte';

	let {
		kids,
		find,
		hit
	}: {
		kids: Kid[];
		find: Find;
		/** The search found this one itself. */
		hit: (kid: Kid) => boolean;
	} = $props();

	const going = $derived(kids.filter((k) => k.turn !== 'rest'));
	const done = $derived(kids.filter((k) => k.turn === 'rest'));
	let opened = $state(false);
	const all = $derived(opened || done.some(hit));
</script>

{#snippet line(k: Kid)}
	<a
		href={k.href}
		title={k.line ? `${k.title}\n${k.line}` : k.title}
		class="flex gap-1.5 rounded-sm py-0.5 pr-2.5 pl-2 text-xs text-sidebar-foreground/70 hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground pointer-coarse:py-1.5"
		data-testid="side-kid"
		data-turn={k.turn}
	>
		<span class="flex h-4 items-center"
			><Mark turn={k.turn} running={k.turn !== 'rest'} small /></span
		>
		<span class="min-w-0 flex-1">
			<span class="block truncate"><Highlight text={k.title} words={find.words} /></span>
			<Said {find} id={k.id} title={k.title} />
		</span>
		<span class="shrink-0 text-muted-foreground tabular-nums">{ago(live.now - k.since)}</span>
	</a>
{/snippet}

<div
	class="mb-1 ml-[1.0625rem] flex flex-col border-l border-sidebar-border pl-1.5"
	data-testid="side-kids"
>
	{#each going as k (k.id)}{@render line(k)}{/each}
	{#if done.length}
		<button
			type="button"
			class="flex items-center gap-1.5 rounded-sm py-0.5 pr-2.5 pl-2 text-left text-xs text-muted-foreground hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground pointer-coarse:py-1.5"
			aria-expanded={all}
			onclick={() => (opened = !opened)}
		>
			<ChevronRightIcon class="size-3 transition-transform {all ? 'rotate-90' : ''}" />
			{done.length} finished
		</button>
		{#if all}{#each done as k (k.id)}{@render line(k)}{/each}{/if}
	{/if}
</div>
