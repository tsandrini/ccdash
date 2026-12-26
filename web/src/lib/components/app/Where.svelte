<script lang="ts">
	// Where a session runs, on one line: host (when there are several),
	// workspace, project (else the directory), git branch, the worktree it
	// runs in, model, background id.
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import type { Session } from '#lib/api/types.js';
	import { place, worktreeOf } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { isAgent } from '#lib/session.js';

	let {
		session: s,
		workspace = false,
		class: className = ''
	}: { session: Session; workspace?: boolean; class?: string } = $props();

	// NOTE: a root session without a project would repeat the workspace's name
	const dir = $derived(place(s.cwd));
	const worktree = $derived(worktreeOf(s.cwd));
	const before = $derived(
		[
			live.multiHost ? s.host : null,
			workspace && s.workspace ? live.wsName(s.workspace) : null,
			s.project ?? (workspace && dir === s.workspace ? null : dir)
		]
			.filter(Boolean)
			.join(' · ')
	);
	const after = $derived(
		[s.model, isAgent(s) && s.short_id ? `bg ${s.short_id}` : null].filter(Boolean).join(' · ')
	);
</script>

<span
	class="flex min-w-0 items-center gap-1 text-xs text-muted-foreground {className}"
	title={s.cwd}
>
	<span class="truncate">{before}</span>
	{#if s.branch}
		<span class="inline-flex max-w-[45%] min-w-0 items-center gap-0.5" title="Branch {s.branch}">
			<GitBranchIcon class="size-3 shrink-0" aria-label="branch" />
			<span class="truncate">{s.branch}</span>
		</span>
	{/if}
	{#if worktree && worktree !== s.branch}
		<span class="inline-flex max-w-[35%] min-w-0 items-center gap-0.5" title="Worktree {worktree}">
			<FolderGitIcon class="size-3 shrink-0" aria-label="worktree" />
			<span class="truncate">{worktree}</span>
		</span>
	{/if}
	{#if after}<span class="truncate">· {after}</span>{/if}
</span>
