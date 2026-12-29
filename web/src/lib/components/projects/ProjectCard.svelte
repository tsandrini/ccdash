<script lang="ts">
	// A project in the overview: open issues by priority, in progress, the
	// live sessions with their claims, the last progress, hot documents.
	import LockIcon from '@lucide/svelte/icons/lock';
	import type { Project } from '#lib/api/types.js';
	import { fmtStamp } from '#lib/format.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { noteHref, projectHref } from '#lib/notes.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { privacy } from '#lib/private.svelte.js';
	import { cardFacts } from '#lib/project-card.js';
	import { projectMenu } from '#lib/session-menu.js';
	import CardFigures from './CardFigures.svelte';
	import CardSessions from './CardSessions.svelte';

	let { ws, project: p }: { ws: string; project: Project } = $props();

	const sessions = $derived(
		live.list.filter((s) => s.activity !== 'gone' && s.workspace === ws && s.project === p.project)
	);
	const facts = $derived(cardFacts(p));
	const hot = $derived(p.docs.filter((d) => d.hot).slice(0, 3));
	const last = $derived(p.latest);
</script>

<article
	class="flex flex-col gap-2 rounded-lg border bg-card p-3 text-sm data-menu-open:border-ring"
	{@attach contextMenu(() => projectMenu(ws, p.project, p.project ?? live.wsName(ws)))}
>
	<a href={projectHref(ws, p.project)} class="flex items-baseline gap-2 hover:underline">
		<h3 class="truncate font-semibold">{p.project}</h3>
		{#if privacy.isPrivate(ws, p.project)}
			<LockIcon class="size-3.5 shrink-0 self-center text-muted-foreground" aria-label="Private" />
		{/if}
	</a>
	{#if facts.empty}
		<p class="text-xs text-muted-foreground" data-testid="project-empty">
			No notes yet: sessions working in it file them here.
		</p>
	{:else}
		<CardFigures {facts} />
	{/if}
	<CardSessions {sessions} />
	{#if last}
		<button
			type="button"
			class="flex flex-col gap-0.5 text-left text-xs hover:underline"
			onclick={() => notePanel.show(ws, last.slug)}
		>
			<span class="text-muted-foreground">Last progress · {fmtStamp(last.logged_at)}</span>
			<span class="line-clamp-2">{last.title}</span>
		</button>
	{/if}
	{#if hot.length}
		<div class="flex flex-wrap items-center gap-1 text-xs">
			<span class="text-muted-foreground">Hot docs</span>
			{#each hot as d (d.slug)}
				<a class="rounded-full border px-2 py-0.5 hover:bg-accent" href={noteHref(ws, d.slug)}
					>{d.title}</a
				>
			{/each}
		</div>
	{/if}
</article>
