<script lang="ts">
	// What belongs to a workspace as a whole and to none of its projects:
	// its own notes and the sessions at its root. A line of the workspace's
	// frame, not a card beside the projects'.
	import type { Project } from '#lib/api/types.js';
	import { live } from '#lib/live/store.svelte.js';
	import { noteHref } from '#lib/notes.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { cardFacts } from '#lib/project-card.js';
	import { fmtStamp } from '#lib/format.js';
	import CardFigures from './CardFigures.svelte';
	import CardSessions from './CardSessions.svelte';

	let { ws, own }: { ws: string; own: Project | null } = $props();

	const sessions = $derived(
		live.list.filter((s) => s.activity !== 'gone' && s.workspace === ws && !s.project)
	);
	const facts = $derived(own && cardFacts(own));
	const hot = $derived((own?.docs ?? []).filter((d) => d.hot).slice(0, 3));
	const last = $derived(own?.latest);
</script>

{#if sessions.length || (facts && !facts.empty)}
	<div class="flex flex-col gap-1.5 border-b px-3 py-2 text-sm" data-testid="workspace-own-{ws}">
		<div class="flex flex-wrap items-center gap-x-3 gap-y-1">
			<span class="text-xs font-medium" title="Notes and sessions that belong to no single project"
				>For the whole workspace</span
			>
			{#if facts && !facts.empty}<CardFigures {facts} />{/if}
			{#if last}
				<button
					type="button"
					class="min-w-0 truncate text-left text-xs hover:underline"
					title="Last progress · {fmtStamp(last.logged_at)}"
					onclick={() => notePanel.show(ws, last.slug)}
					><span class="text-muted-foreground">Last progress</span> {last.title}</button
				>
			{/if}
			{#each hot as d (d.slug)}
				<a
					class="max-w-full truncate rounded-full border bg-card px-2 py-0.5 text-xs hover:bg-accent"
					href={noteHref(ws, d.slug)}>{d.title}</a
				>
			{/each}
		</div>
		<CardSessions {sessions} />
	</div>
{/if}
