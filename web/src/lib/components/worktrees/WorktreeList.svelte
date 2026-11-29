<script lang="ts">
	// The linked git worktrees the machines report: where sessions change a
	// repository without touching its base checkout. One card each with its
	// branch, what is uncommitted in it, how far it is from the base
	// checkout, its size, its last change, the sessions seen in it, and
	// where it stands in the sync between machines.
	// Narrowed to a workspace, a project or a machine by the caller.
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import type { HostWorktrees, WorktreeView } from '#lib/api/types.js';
	import { Unauthorized, query } from '#lib/api/client.js';
	import { fetchWorktrees } from '#lib/api/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import StateChip from '#lib/components/workspace/StateChip.svelte';
	import { fmtBytes, fmtDuration, fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { label } from '#lib/session.js';
	import { standing, syncNote } from '#lib/worktrees.js';

	let {
		ws = null,
		project = undefined,
		host = null
	}: {
		/** Only this workspace's. */
		ws?: string | null;
		/** Only this project's; null is the workspace root's own repository,
		 * undefined every project. */
		project?: string | null;
		/** Only this machine's. */
		host?: string | null;
	} = $props();

	type Row = WorktreeView & { host: string; at: number };

	let hosts = $state<HostWorktrees[] | null>(null);
	let failed = $state(false);

	async function load() {
		try {
			hosts = (await fetchWorktrees()).hosts;
			failed = false;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			failed = true;
		}
	}

	$effect(() => {
		void live.worktrees.n;
		if (live.ready) load();
	});

	const rows = $derived(
		(hosts ?? [])
			.filter((h) => host === null || h.host === host)
			.flatMap((h) => h.worktrees.map((w): Row => ({ ...w, host: h.host, at: h.at })))
			.filter((w) => ws === null || w.workspace === ws)
			.filter((w) => project === undefined || (w.project ?? null) === project)
			.sort(
				(a, b) =>
					a.workspace.localeCompare(b.workspace) ||
					(a.project ?? '').localeCompare(b.project ?? '') ||
					a.name.localeCompare(b.name) ||
					a.host.localeCompare(b.host)
			)
	);

	const offline = (name: string) => !live.hosts.find((h) => h.name === name)?.connected;

	const where = (w: Row) =>
		[
			ws === null ? w.workspace : null,
			project === undefined ? (w.project ?? 'workspace root') : null,
			host === null && live.multiHost ? w.host : null
		]
			.filter(Boolean)
			.join(' · ');
</script>

{#if hosts === null}
	<p class="text-sm text-muted-foreground">
		{failed ? 'The worktrees could not be loaded.' : 'Loading…'}
	</p>
{:else if !rows.length}
	<p class="text-sm text-muted-foreground">No worktree here.</p>
{:else}
	<div class="grid grid-cols-1 gap-2 md:grid-cols-2">
		{#each rows as w (`${w.host}:${w.path}`)}
			{@const s = standing(w)}
			{@const sync = syncNote(w)}
			<article
				class="flex min-w-0 flex-col gap-1 rounded-lg border bg-card p-3 text-sm"
				title={w.path}
			>
				<span class="flex min-w-0 items-center gap-2">
					<FolderGitIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
					<a
						class="truncate font-medium hover:underline"
						href="/worktrees{query({ host: w.host, path: w.path })}">{w.name}</a
					>
					<Badge variant={s.tone} class="ml-auto shrink-0">{s.text}</Badge>
				</span>
				{#if where(w)}
					<span class="truncate text-xs text-muted-foreground">{where(w)}</span>
				{/if}
				<span class="flex min-w-0 items-center gap-1 text-xs text-muted-foreground">
					<GitBranchIcon class="size-3 shrink-0" aria-label="branch" />
					<span class="truncate font-mono">{w.branch ?? `${w.head} (detached)`}</span>
					{#if w.behind}
						<span class="shrink-0">· {w.behind} behind {w.base ?? 'the base checkout'}</span>
					{/if}
				</span>
				<span class="text-xs text-muted-foreground">
					{#if !w.missing && w.changed_at}
						changed {fmtDuration(Math.max(0, live.now - w.changed_at))} ago
					{/if}
					{#if w.size !== null}· {fmtBytes(w.size)}{/if}
					{#if w.locked}· locked{/if}
					{#if offline(w.host)}· {w.host} is offline, as of {fmtStamp(w.at)}{/if}
				</span>
				{#if sync}
					<span
						class="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted-foreground"
						title={sync.detail ?? undefined}
						data-testid="worktree-card-sync"
					>
						<span class="font-medium">Between machines</span>
						{#if sync.state}<StateChip state={sync.state} detail={sync.detail} />{/if}
						{#if sync.text}<span class="min-w-0">{sync.text}</span>{/if}
					</span>
				{/if}
				{#if w.made_by}
					{@const maker = live.sessions.get(w.made_by)}
					<span class="truncate text-xs text-muted-foreground">
						Made for
						{#if maker}
							<a class="text-foreground hover:underline" href="/sessions/{w.made_by}"
								>{label(maker)}</a
							>
						{:else}
							a session that is gone ({w.made_by.slice(0, 8)})
						{/if}
						{#if w.made_at}· {fmtStamp(w.made_at)}{/if}
					</span>
				{/if}
				{#if w.sessions.length}
					<span class="flex min-w-0 flex-wrap gap-x-2 text-xs">
						<span class="font-medium text-muted-foreground">Sessions</span>
						{#each w.sessions as id (id)}
							{@const session = live.sessions.get(id)}
							<a class="truncate hover:underline" href="/sessions/{id}"
								>{session ? label(session) : id.slice(0, 8)}</a
							>
						{/each}
					</span>
				{/if}
			</article>
		{/each}
	</div>
{/if}
