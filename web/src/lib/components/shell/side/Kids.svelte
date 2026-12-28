<script lang="ts">
	// What runs under a session, subagents and the sessions it started
	// alike: what still goes is listed, what is done is one line to open. A
	// subagent's link looks into it on its session's page; a session has its
	// context menu, a subagent has nothing to do to it.
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import { page } from '$app/state';
	import { follow, lookedInto } from '#lib/agent-run.svelte.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { sessionMenu } from '#lib/session-menu.js';
	import { ago, going, type Kid } from '#lib/side-list.js';
	import Mark from './Mark.svelte';
	import Said, { type Find } from './Said.svelte';

	let {
		kids,
		find,
		hit,
		full = false
	}: {
		kids: Kid[];
		find: Find;
		/** The search found this one itself. */
		hit: (kid: Kid) => boolean;
		/** With what is done, unfolded. */
		full?: boolean;
	} = $props();

	const seen = $derived(page.params.id ? lookedInto(page.params.id) : null);
	const on = $derived(going(kids));
	const done = $derived(kids.filter((k) => !on.includes(k)));
	let picked = $state<boolean | null>(null);
	const all = $derived(done.some(hit) || (picked ?? (full || done.some((k) => k.id === seen))));
</script>

{#snippet line(k: Kid)}
	<a
		href={k.href}
		onclick={(e) => k.agent && follow(e, k.session, k.id)}
		title={k.line ? `${k.title}\n${k.line}` : k.title}
		aria-current={seen === k.id ? 'true' : undefined}
		style="padding-left:{0.5 + 0.875 * k.depth}rem"
		class="flex gap-1.5 rounded-sm py-0.5 pr-2.5 text-xs text-sidebar-foreground/70 hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground aria-[current]:bg-sidebar-foreground/8 aria-[current]:text-sidebar-foreground data-menu-open:bg-sidebar-foreground/8 pointer-coarse:py-1.5"
		data-testid="side-kid"
		data-turn={k.turn}
		{@attach contextMenu(() => {
			const s = k.agent ? undefined : live.sessions.get(k.id);
			return s ? sessionMenu(s, k.href) : null;
		})}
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
	{#each on as k (k.id)}{@render line(k)}{/each}
	{#if done.length}
		<button
			type="button"
			class="flex items-center gap-1.5 rounded-sm py-0.5 pr-2.5 pl-2 text-left text-xs text-muted-foreground hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground pointer-coarse:py-1.5"
			aria-expanded={all}
			onclick={() => (picked = !all)}
		>
			<ChevronRightIcon class="size-3 transition-transform {all ? 'rotate-90' : ''}" />
			{done.length} finished
		</button>
		{#if all}{#each done as k (k.id)}{@render line(k)}{/each}{/if}
	{/if}
</div>
