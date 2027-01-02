<script lang="ts">
	// An open issue as a card of the board: its title and how long ago it
	// moved; what can be done with it is there under the pointer, and under
	// "…" where there is none.
	import type { Issue } from '#lib/api/types.js';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { issueMenu } from '#lib/issue-menu.js';
	import { live } from '#lib/live/store.svelte.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { bare } from '#lib/now.js';
	import { ago } from '#lib/side-list.js';
	import IssueActions from './IssueActions.svelte';

	let {
		ws,
		issue,
		showProject,
		words = []
	}: {
		ws: string;
		issue: Issue;
		showProject: boolean;
		words?: string[];
	} = $props();

	const moved = $derived(Math.max(issue.updated_at, issue.last_progress?.updated_at ?? 0));
</script>

<article
	class="group/issue relative rounded-lg border bg-card px-2.5 pt-2 pb-1 text-sm transition-colors hover:border-foreground/25 data-menu-open:border-ring"
	data-testid="board-issue"
	{@attach contextMenu(() => issueMenu(ws, issue))}
>
	<button
		type="button"
		class="line-clamp-2 w-full text-left leading-5 wrap-break-word after:absolute after:inset-0 @max-2xl:line-clamp-3"
		title={bare(issue.title)}
		onclick={() => notePanel.show(ws, issue.slug)}
		><Highlight text={bare(issue.title)} {words} /></button
	>
	<div class="relative flex h-6 items-center gap-2 text-xs text-muted-foreground">
		{#if showProject && issue.project}<span class="truncate">{issue.project}</span>{/if}
		<span class="shrink-0 tabular-nums">{ago(live.now - moved)}</span>
		<span class="relative z-[1] -mr-1.5 ml-auto pointer-fine:hidden"
			><MoreButton label="Actions for {issue.title}" menu={() => issueMenu(ws, issue)} /></span
		>
		<span
			class="absolute -right-1 z-[1] hidden bg-card pl-2 pointer-fine:group-focus-within/issue:block pointer-fine:group-hover/issue:block"
			><IssueActions {ws} {issue} /></span
		>
	</div>
</article>
