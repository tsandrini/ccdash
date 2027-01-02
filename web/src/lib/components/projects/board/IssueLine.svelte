<script lang="ts">
	// An issue in a line: its title, who is on it, how long ago it moved.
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
	}: { ws: string; issue: Issue; showProject: boolean; words?: string[] } = $props();

	const closed = $derived(issue.status === 'archived');
	const moved = $derived(
		issue.closed_at ?? Math.max(issue.updated_at, issue.last_progress?.updated_at ?? 0)
	);
</script>

<article
	class="group/issue relative flex min-w-0 items-start gap-3 px-3 py-1.5 text-sm hover:bg-accent/40 data-menu-open:bg-accent/60 pointer-coarse:py-2.5"
	data-testid="board-issue"
	{@attach contextMenu(() => issueMenu(ws, issue))}
>
	<div class="min-w-0 flex-1">
		<button
			type="button"
			class="line-clamp-2 w-full text-left leading-5 after:absolute after:inset-0 @3xl:block @3xl:truncate {closed
				? 'text-muted-foreground'
				: ''}"
			title={bare(issue.title)}
			onclick={() => notePanel.show(ws, issue.slug)}
			><Highlight text={bare(issue.title)} {words} /></button
		>
		{#if issue.working}
			<a
				href="/sessions/{issue.working.session}"
				class="relative z-[1] inline-flex max-w-full items-center gap-1.5 text-xs text-muted-foreground hover:underline"
			>
				<i class="size-1.5 shrink-0 rounded-full bg-working" aria-hidden="true"></i>
				<span class="truncate">{issue.working.label}</span>
				<span class="shrink-0">{issue.working.claimed ? 'is on it' : 'wrote today'}</span>
			</a>
		{/if}
	</div>
	<span class="relative flex h-5 shrink-0 items-center gap-3 text-xs text-muted-foreground">
		{#if showProject && issue.project}<span
				class="max-w-36 truncate pointer-fine:group-focus-within/issue:invisible pointer-fine:group-hover/issue:invisible"
				>{issue.project}</span
			>{/if}
		<span
			class="w-7 text-right tabular-nums pointer-fine:group-focus-within/issue:invisible pointer-fine:group-hover/issue:invisible"
			>{ago(live.now - moved)}</span
		>
		<span class="relative z-[1] -mx-1.5 pointer-fine:hidden"
			><MoreButton label="Actions for {issue.title}" menu={() => issueMenu(ws, issue)} /></span
		>
		<span
			class="absolute -right-1 z-[1] hidden pointer-fine:group-focus-within/issue:block pointer-fine:group-hover/issue:block"
			><IssueActions {ws} {issue} /></span
		>
	</span>
</article>
