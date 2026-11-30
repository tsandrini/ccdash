<script lang="ts">
	// A worktree in a session's chat, where a tool call made, entered, left
	// or removed one: a card that stays live (what it holds now, its last
	// change, where it stands between machines) and opens the worktree in
	// the session's side pane; a line once it is gone.
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import StateChip from '#lib/components/workspace/StateChip.svelte';
	import { fmtDuration, fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import {
		standing,
		syncNote,
		worktreeHref,
		type Copy,
		type WorktreeEvent
	} from '#lib/worktrees.js';

	let {
		event,
		at,
		worktree: w,
		name,
		onopen
	}: {
		event: WorktreeEvent;
		/** When the call ran. */
		at: number;
		/** The worktree as its machine reports it now; null once it is gone. */
		worktree: Copy | null;
		/** What the call named it, for one that is gone. */
		name: string | null;
		/** Opens it next to the chat; without it the card links to its page. */
		onopen?: (w: Copy) => void;
	} = $props();

	const VERB: Record<WorktreeEvent['op'], string> = {
		new: 'Made a worktree',
		enter: 'Entered a worktree',
		exit: 'Left the worktree',
		remove: 'Removed a worktree'
	};

	const stand = $derived(w ? standing(w) : null);
	const sync = $derived(w ? syncNote(w) : null);
	const gone = $derived(event.op === 'remove' || event.op === 'exit' || !w);
</script>

<div class="flex flex-col items-start gap-1" data-testid="worktree-card" data-op={event.op}>
	<span class="flex items-center gap-1 text-xs text-muted-foreground">
		<FolderGitIcon class="size-3.5" aria-hidden="true" />
		{VERB[event.op]}{gone && name ? `: ${name}` : ''} · {fmtStamp(at)}
	</span>
	{#if !gone && w}
		<a
			href={worktreeHref(w)}
			class="flex w-full max-w-[90%] min-w-0 flex-col gap-1 rounded-lg border bg-card px-3 py-2 text-sm hover:bg-accent/40"
			title={w.path}
			onclick={(e) => {
				// NOTE: a modified click still opens the page, in a new tab
				if (!onopen || e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
				e.preventDefault();
				onopen(w);
			}}
		>
			<span class="flex min-w-0 items-center gap-2">
				<span class="truncate font-medium">{w.name}</span>
				<span class="inline-flex min-w-0 items-center gap-0.5 text-xs text-muted-foreground">
					<GitBranchIcon class="size-3 shrink-0" aria-label="branch" />
					<span class="truncate font-mono">{w.branch ?? `${w.head} (detached)`}</span>
				</span>
				{#if stand}<Badge variant={stand.tone} class="ml-auto shrink-0">{stand.text}</Badge>{/if}
			</span>
			<span class="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
				<span class="truncate"
					>{[w.project ?? w.workspace, live.multiHost ? w.host : null]
						.filter(Boolean)
						.join(' · ')}</span
				>
				{#if !w.missing && w.changed_at}
					<span>changed {fmtDuration(Math.max(0, live.now - w.changed_at))} ago</span>
				{/if}
				{#if sync}
					<span class="inline-flex items-center gap-1" title={sync.detail ?? undefined}>
						{#if sync.state}<StateChip state={sync.state} detail={sync.detail} />{/if}
						{sync.text}
					</span>
				{/if}
				<span class="ml-auto shrink-0">{onopen ? 'Show its changes →' : 'Open ↗'}</span>
			</span>
		</a>
	{:else if event.op === 'new' || event.op === 'enter'}
		<span class="text-xs text-muted-foreground">It is no longer there.</span>
	{/if}
</div>
