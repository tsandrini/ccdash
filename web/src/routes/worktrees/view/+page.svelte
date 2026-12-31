<script lang="ts">
	// One worktree on one machine, for review: where it stands, the sessions
	// around it, the commands that land its work (ccdash never commits: they
	// are for a terminal), where it is on the other machines when worktrees
	// travel, what it holds that its base checkout lacks as a diff per file
	// (followed live while a session works in it), and its removal once
	// nothing would be lost.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import type { Session } from '#lib/api/types.js';
	import { ApiError, Unauthorized } from '#lib/api/client.js';
	import { removeWorktree } from '#lib/api/index.js';
	import CodeBlock from '#lib/components/session/CodeBlock.svelte';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import StateBadge from '#lib/components/app/StateBadge.svelte';
	import TryButton from '#lib/components/worktrees/TryButton.svelte';
	import WorktreeChanges from '#lib/components/worktrees/WorktreeChanges.svelte';
	import WorktreeSync from '#lib/components/worktrees/WorktreeSync.svelte';
	import { fmtBytes, fmtDuration, fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { busy, label, shown } from '#lib/session.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { runOn } from '#lib/run.svelte.js';
	import { landing, removable, repoOf, standing, tryable } from '#lib/worktrees.js';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import type { MenuItem } from '#lib/menu.js';
	import InBar from '#lib/components/shell/InBar.svelte';
	import GitMergeIcon from '@lucide/svelte/icons/git-merge';
	import ClipboardIcon from '@lucide/svelte/icons/clipboard';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square';
	import { copyAndSay } from '#lib/copied.js';
	import { access } from '#lib/access.svelte.js';
	import { shell } from '#lib/shell.svelte.js';

	const host = $derived(page.url.searchParams.get('host') ?? '');
	const path = $derived(page.url.searchParams.get('path') ?? '');

	const store = useWorktrees();
	const worktree = $derived(store.copies.find((w) => w.host === host && w.path === path) ?? null);

	let error = $state('');
	/** What the machine said to Try it here or Put it back. */
	let said = $state('');
	let removing = $state(false);
	let notice = $state('');

	const failed = (e: unknown) => {
		if (e instanceof Unauthorized) live.needToken = true;
		return e instanceof ApiError || e instanceof Error ? e.message : String(e);
	};

	async function remove() {
		removing = true;
		try {
			notice = (await removeWorktree(host, path)).message;
			error = '';
			goto('/worktrees');
		} catch (e) {
			error = failed(e);
		}
		removing = false;
	}

	// NOTE: read again when the machine reports the worktree changed
	const stamp = $derived(
		worktree
			? `${worktree.changed}:${worktree.untracked}:${worktree.ahead}:${worktree.changed_at}:${worktree.missing}`
			: ''
	);
	const stand = $derived(worktree ? standing(worktree) : null);
	const commands = $derived(worktree ? landing(worktree) : []);
	/** The repository's directory name, for the words about trying it. */
	const repoName = $derived((worktree && repoOf(worktree)?.split('/').pop()) || 'the repository');
	const offline = $derived(!live.connected(host));
	const maker = $derived(worktree?.made_by ? live.sessions.get(worktree.made_by) : undefined);
	/** The running sessions seen in it. */
	const sessions = $derived(
		(worktree?.sessions ?? [])
			.map((id) => live.sessions.get(id))
			.filter((s): s is Session => !!s && s.activity !== 'gone')
	);

	const shellThere = $derived(
		commands.length > 0 && live.connected(host) && live.features(host).terminal
	);
	const land = () =>
		worktree &&
		runOn({
			host,
			cwd: repoOf(worktree) ?? worktree.path,
			commands,
			title: `land ${worktree.name}`
		});
	const actions = (): MenuItem[][] => {
		const w = worktree;
		if (!w) return [];
		const kept = removable(w) ? null : 'It has work its base checkout lacks';
		return [
			sessions.slice(0, 3).map((s) => ({
				id: `session-${s.id}`,
				label: 'Open its session',
				about: label(s),
				icon: MessageSquareIcon,
				run: () => goto(`/sessions/${s.id}`)
			})),
			commands.length
				? [
						{
							id: 'copy-landing',
							label: 'Copy the commands that land it',
							icon: ClipboardIcon,
							run: () => void copyAndSay(commands.join('\n'), 'Commands')
						}
					]
				: [],
			[
				{
					id: 'remove',
					label: w.missing ? 'Clear it' : 'Remove the worktree',
					about: w.missing
						? 'Its directory is gone; git still lists it'
						: 'Nothing is lost with it',
					icon: Trash2Icon,
					destructive: true,
					why:
						access.why('worktrees:manage') ??
						(offline ? `${host} is offline` : removing ? 'Being removed' : kept),
					run: remove
				}
			]
		];
	};
</script>

<svelte:head>
	<title>{worktree ? `${worktree.name} · Worktrees` : 'Worktree'} · ccdash</title>
</svelte:head>

<div class="mx-auto flex w-full max-w-5xl flex-col gap-5 p-4">
	{#snippet mark()}
		{#if stand}<Badge variant={stand.tone} class="shrink-0">{stand.text}</Badge>{/if}
	{/snippet}
	<PageHead
		title={worktree?.name ?? 'Worktree'}
		crumbs={[{ label: 'Worktrees', href: '/worktrees' }]}
		{mark}
		{actions}
		scoped={false}
	/>
	{#if worktree && shellThere}
		<InBar place="main">
			<Button
				size="sm"
				class={shell.phone ? 'self-end' : 'h-8'}
				data-testid="worktree-land"
				needs="shells:use"
				title="A shell on {host} in its repository; each command that lands it is put at the prompt for you to change and send"
				onclick={land}><GitMergeIcon /> Land it…</Button
			>
		</InBar>
	{/if}
	{#if store.hosts === null}
		<p class="text-sm text-muted-foreground">
			{store.failed ? 'The worktrees could not be loaded.' : 'Loading…'}
		</p>
	{:else if !worktree}
		<p class="text-sm text-muted-foreground">
			{notice || `No worktree at ${path} on ${host}: it may have been removed.`}
		</p>
	{:else}
		{@const w = worktree}
		<header class="flex flex-col gap-1">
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
			{#if sessions.length}
				<span class="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 text-xs">
					<span class="font-medium text-muted-foreground">At work in it</span>
					{#each sessions as s (s.id)}
						<a
							class="inline-flex min-w-0 items-center gap-1.5 hover:underline"
							href="/sessions/{s.id}"
						>
							<StateBadge activity={shown(s)} />
							<span class="truncate">{label(s)}</span>
						</a>
					{/each}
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

		{#if w.tried || tryable(w)}
			<section class="flex flex-col gap-1" data-testid="worktree-tryout">
				<h2 class="text-base font-semibold">Try it</h2>
				<p class="text-sm text-muted-foreground">
					{#if w.tried}
						Its changes are in {repoName} on {host} now, uncommitted, and follow it as it changes: what
						runs there (a dev server, the tests) sees them. Putting it back restores those files; one
						you changed there since is left as it is.
					{:else}
						Puts its changes into {repoName} on {host} as uncommitted changes that follow it, so what
						already runs there with its data shows them. Refused where {repoName} has changes of its own
						in the same files; one worktree at a time.
					{/if}
				</p>
				<span class="flex flex-wrap items-center gap-2">
					<TryButton
						{w}
						onsaid={(message, refused) => {
							said = refused ? '' : message;
							error = refused ? message : '';
							store.load();
						}}
					/>
					{#if said}<span class="text-sm text-muted-foreground" role="status">{said}</span>{/if}
				</span>
			</section>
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

		{#if !w.missing}
			<WorktreeChanges {host} {path} {stamp} watch={sessions.some(busy)} expanded />
		{/if}
	{/if}
</div>
