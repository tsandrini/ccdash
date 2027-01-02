<script lang="ts">
	// What a progress entry says: its first line, what follows it quieter on
	// the same lines; a click unfolds the whole of it in place.
	import CircleCheckIcon from '@lucide/svelte/icons/circle-check';
	import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
	import type { Entry } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import Prose from '#lib/components/session/Prose.svelte';
	import { entryParts } from '#lib/notes.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { bare } from '#lib/now.js';
	import type { EntryReader } from './reader.svelte.js';

	let {
		ws,
		entry: e,
		words,
		reader,
		issue = true
	}: {
		ws: string;
		entry: Entry;
		words: string[];
		reader: EntryReader;
		/** Name the issue it is on. */
		issue?: boolean;
	} = $props();

	const parts = $derived(entryParts(e));
	const open = $derived(Boolean(reader.open[e.slug]));
	const body = $derived(reader.bodies[e.slug]);
</script>

<div class="min-w-0 flex-1">
	<button
		type="button"
		class="w-full text-left text-sm leading-5 {open ? '' : 'line-clamp-2'}"
		aria-expanded={open}
		onclick={() => reader.toggle(e)}
	>
		<span class={open ? 'font-medium' : ''}><Highlight text={parts.head} {words} /></span>
		{#if parts.rest && !open}<span class="ml-1 text-muted-foreground"
				><Highlight text={parts.rest} {words} /></span
			>{/if}
	</button>
	{#if open}
		<div class="mt-1.5 mb-2 text-sm">
			{#if body?.trim()}
				<Prose html={body} onnote={(slug) => notePanel.show(ws, slug)} />
			{:else if reader.failed[e.slug]}
				<p class="text-xs text-critical" role="alert">{reader.failed[e.slug]}</p>
			{:else if body === undefined}
				<p class="text-xs text-muted-foreground">Loading…</p>
			{/if}
			<button
				type="button"
				class="mt-1 text-xs text-muted-foreground hover:text-foreground hover:underline"
				onclick={() => notePanel.show(ws, e.slug)}>Open the entry</button
			>
		</div>
	{/if}
	{#if issue && e.on}
		{@const on = e.on}
		{@const closed = on.status === 'archived'}
		<button
			type="button"
			class="flex max-w-full min-w-0 items-center gap-1 text-xs text-muted-foreground hover:text-foreground hover:underline"
			title={closed ? 'This issue is closed' : 'This issue is open'}
			onclick={() => notePanel.show(ws, on.slug)}
		>
			{#if closed}<CircleCheckIcon class="size-3 shrink-0 text-your-turn" />
			{:else}<CircleDotIcon class="size-3 shrink-0" />{/if}
			<span class="truncate">{bare(on.title ?? on.slug)}</span>
		</button>
	{/if}
</div>
