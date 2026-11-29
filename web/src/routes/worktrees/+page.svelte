<script lang="ts">
	// One worktree, for review: where it stands, the commands that land its
	// work (ccdash never commits: they are for a terminal), where it is on
	// the other machines when worktrees travel, what it holds that its base
	// checkout lacks as a diff per file, and its removal once nothing would
	// be lost. The diff is read on the worktree's machine when the page
	// asks; nothing of it is kept.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import type { Changes, WorktreeView } from '#lib/api/types.js';
	import { ApiError, Unauthorized } from '#lib/api/client.js';
	import { fetchWorktreeChanges, fetchWorktrees, removeWorktree } from '#lib/api/index.js';
	import CodeBlock from '#lib/components/session/CodeBlock.svelte';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import WorktreeSync from '#lib/components/worktrees/WorktreeSync.svelte';
	import { fmtBytes, fmtDuration, fmtStamp, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { label } from '#lib/session.js';
	import { diffFiles, landing, removable, standing } from '#lib/worktrees.js';

	/** Lines of one file's diff shown before the rest is cut. */
	const FILE_LINES = 1500;

	const host = $derived(page.url.searchParams.get('host') ?? '');
	const path = $derived(page.url.searchParams.get('path') ?? '');

	let worktree = $state<(WorktreeView & { at: number }) | null>(null);
	let listed = $state(false);
	let changes = $state<Changes | null>(null);
	let loading = $state(false);
	let error = $state('');
	let removing = $state(false);
	let notice = $state('');

	const failed = (e: unknown) => {
		if (e instanceof Unauthorized) live.needToken = true;
		return e instanceof ApiError || e instanceof Error ? e.message : String(e);
	};

	async function find() {
		try {
			const mine = (await fetchWorktrees()).hosts.find((h) => h.host === host);
			const found = mine?.worktrees.find((w) => w.path === path);
			worktree = found && mine ? { ...found, at: mine.at } : null;
		} catch (e) {
			error = failed(e);
		}
		listed = true;
	}

	async function load() {
		loading = true;
		try {
			changes = await fetchWorktreeChanges(host, path);
			error = '';
		} catch (e) {
			error = failed(e);
		}
		loading = false;
	}

	async function remove() {
		removing = true;
		try {
			notice = (await removeWorktree(host, path)).message;
			error = '';
			const back = worktree?.project
				? `/projects/${encodeURIComponent(worktree.workspace)}/${encodeURIComponent(worktree.project)}?tab=worktrees`
				: '/projects';
			goto(back);
		} catch (e) {
			error = failed(e);
		}
		removing = false;
	}

	$effect(() => {
		void live.worktrees.n;
		void host;
		void path;
		if (live.ready) find();
	});

	// NOTE: read again when the machine reports the worktree changed
	const stamp = $derived(
		worktree
			? `${worktree.changed}:${worktree.untracked}:${worktree.ahead}:${worktree.changed_at}:${worktree.missing}`
			: ''
	);
	$effect(() => {
		void stamp;
		if (live.ready && worktree && !worktree.missing) load();
	});

	const stand = $derived(worktree ? standing(worktree) : null);
	const commands = $derived(worktree ? landing(worktree) : []);
	const files = $derived(changes ? diffFiles(changes.diff) : []);
	const totals = $derived(
		(changes?.files ?? []).reduce(
			(sum, f) => ({ added: sum.added + (f.added ?? 0), removed: sum.removed + (f.removed ?? 0) }),
			{ added: 0, removed: 0 }
		)
	);
	const offline = $derived(!live.hosts.find((h) => h.name === host)?.connected);
	const maker = $derived(worktree?.made_by ? live.sessions.get(worktree.made_by) : undefined);
	const cut = (text: string) => {
		const lines = text.split('\n');
		return lines.length > FILE_LINES
			? `${lines.slice(0, FILE_LINES).join('\n')}\n… ${lines.length - FILE_LINES} more lines`
			: text;
	};
</script>

<div class="mx-auto flex w-full max-w-5xl flex-col gap-5 p-4">
	{#if !listed}
		<p class="text-sm text-muted-foreground">Loading…</p>
	{:else if !worktree}
		<p class="text-sm text-muted-foreground">
			{notice || `No worktree at ${path} on ${host}: it may have been removed.`}
		</p>
	{:else}
		{@const w = worktree}
		<header class="flex flex-col gap-1">
			<span class="flex min-w-0 items-center gap-2">
				<FolderGitIcon class="size-5 shrink-0 text-muted-foreground" aria-hidden="true" />
				<h1 class="truncate text-lg font-semibold">{w.name}</h1>
				{#if stand}<Badge variant={stand.tone} class="shrink-0">{stand.text}</Badge>{/if}
			</span>
			<span class="truncate text-sm text-muted-foreground">
				{[w.workspace, w.project ?? 'workspace root', host].join(' · ')}
			</span>
			<span class="flex min-w-0 items-center gap-1 text-sm text-muted-foreground">
				<GitBranchIcon class="size-3.5 shrink-0" aria-label="branch" />
				<span class="truncate font-mono">{w.branch ?? `${w.head} (detached)`}</span>
				{#if w.behind}<span class="shrink-0"
						>· {w.behind} behind {w.base ?? 'the base checkout'}</span
					>{/if}
			</span>
			<span class="text-xs text-muted-foreground">
				<span class="font-mono break-all">{w.path}</span>
				{#if w.size !== null}· {fmtBytes(w.size)}{/if}
				{#if !w.missing && w.changed_at}· changed {fmtDuration(
						Math.max(0, live.now - w.changed_at)
					)} ago{/if}
				{#if w.locked}· locked{/if}
			</span>
			{#if w.made_by}
				<span class="text-xs text-muted-foreground">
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
			{#if offline}
				<span class="text-xs text-muted-foreground">
					{host} is offline: this is its report of {fmtStamp(w.at)}, and its files cannot be read
					now.
				</span>
			{/if}
		</header>

		{#if error}
			<p class="text-sm text-destructive" role="alert">{error}</p>
		{/if}

		{#if commands.length}
			<section class="flex flex-col gap-1">
				<h2 class="text-base font-semibold">Land it</h2>
				<p class="text-sm text-muted-foreground">
					For your terminal: ccdash commits nothing. Each line runs on its own.
				</p>
				<CodeBlock code={commands.join('\n')} lang="sh" />
			</section>
		{/if}

		{#if live.hub?.features.worktree_sync && !w.missing}
			<WorktreeSync unit={w.unit} {host} />
		{/if}

		{#if removable(w)}
			<section class="flex flex-wrap items-center gap-3">
				<Button variant="outline" size="sm" disabled={removing || offline} onclick={remove}>
					<Trash2Icon class="size-4" aria-hidden="true" />
					{w.missing ? 'Clear it' : 'Remove the worktree'}
				</Button>
				<span class="text-sm text-muted-foreground">
					{w.missing
						? 'Its directory is gone; git still lists it.'
						: 'Nothing is lost with it: no uncommitted file, no commit its base checkout lacks.'}
				</span>
			</section>
		{/if}

		{#if !w.missing}
			<section class="flex flex-col gap-2">
				<span class="flex items-center gap-2">
					<h2 class="text-base font-semibold">Changes</h2>
					{#if changes}
						<span class="text-sm text-muted-foreground">
							{plural(changes.files.length, 'file')} ·
							<span class="text-[var(--working)]">+{totals.added}</span>
							<span class="text-destructive">−{totals.removed}</span>
							· since {changes.base}
						</span>
					{/if}
					<Button
						variant="ghost"
						size="sm"
						class="ml-auto"
						disabled={loading || offline}
						onclick={load}
					>
						<RefreshCwIcon class="size-4 {loading ? 'animate-spin' : ''}" aria-hidden="true" />
						Read again
					</Button>
				</span>
				{#if !changes}
					<p class="text-sm text-muted-foreground">
						{loading ? `Reading it on ${host}…` : 'Not read yet.'}
					</p>
				{:else if !changes.files.length}
					<p class="text-sm text-muted-foreground">Nothing here that its base checkout lacks.</p>
				{:else}
					{#if changes.truncated}
						<p class="text-sm text-muted-foreground">
							There is more than is shown: the diff is cut at 512 kB and large new files are listed
							without their content.
						</p>
					{/if}
					<ul class="flex flex-col text-sm">
						{#each changes.files as f (f.path)}
							<li class="flex min-w-0 items-baseline gap-2">
								<span class="w-16 shrink-0 text-xs text-muted-foreground">{f.status}</span>
								<span class="truncate font-mono text-xs">{f.path}</span>
								<span class="ml-auto shrink-0 font-mono text-xs">
									{#if f.added === null}
										<span class="text-muted-foreground">no text</span>
									{:else}
										<span class="text-[var(--working)]">+{f.added}</span>
										<span class="text-destructive">−{f.removed ?? 0}</span>
									{/if}
								</span>
							</li>
						{/each}
					</ul>
					{#each files as f (f.path)}
						<div class="flex min-w-0 flex-col">
							<h3 class="truncate font-mono text-xs font-medium">{f.path}</h3>
							<CodeBlock code={cut(f.text)} lang="diff" />
						</div>
					{/each}
				{/if}
			</section>
		{/if}
	{/if}
</div>
