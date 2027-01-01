<script lang="ts">
	// The Worktree module: the worktree the session works in (a pick among
	// them when there are several), where it stands and what can be done with
	// it, and the review of its changes. When you are satisfied it lands:
	// its commands go to the terminal, ccdash commits nothing.
	import FlaskConicalIcon from '@lucide/svelte/icons/flask-conical';
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import GitMergeIcon from '@lucide/svelte/icons/git-merge';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import SquareTerminalIcon from '@lucide/svelte/icons/square-terminal';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import Undo2Icon from '@lucide/svelte/icons/undo-2';
	import { goto } from '$app/navigation';
	import { access } from '#lib/access.svelte.js';
	import { ApiError, Unauthorized } from '#lib/api/client.js';
	import { putBackWorktree, removeWorktree, showWorktree, tryWorktree } from '#lib/api/index.js';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { copyAndSay } from '#lib/copied.js';
	import { compose } from '#lib/find.svelte.js';
	import { fmtDuration } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { copyLink, copyPath } from '#lib/menu-links.js';
	import type { Menu, MenuItem } from '#lib/menu.js';
	import { pane, type PaneProps } from '#lib/pane.svelte.js';
	import { reviewOf } from '#lib/review.svelte.js';
	import { useRunner } from '#lib/run.svelte.js';
	import { busy } from '#lib/session.js';
	import { dock } from '#lib/dock.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import { told } from '#lib/told.svelte.js';
	import { cn } from '#lib/utils.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import {
		landing,
		removable,
		sessionWorktrees,
		standing,
		syncNote,
		tryable,
		worktreeHref,
		type Copy
	} from '#lib/worktrees.js';
	import Review from './Review.svelte';

	let { session: s, target, ontarget }: PaneProps = $props();

	const store = useWorktrees();
	const mine = $derived(sessionWorktrees(s, store.copies));
	/** The one asked for, also when the session only looks at it. */
	const asked = $derived(
		target ? (store.copies.find((c) => c.host === s.host && c.path === target) ?? null) : null
	);
	const options = $derived(
		asked && !mine.some((c) => c.path === asked.path) ? [asked, ...mine] : mine
	);
	const w = $derived(asked ?? mine[0] ?? null);
	const stand = $derived(w ? standing(w) : null);
	const sync = $derived(w ? syncNote(w) : null);
	const runner = useRunner();
	/** The lines that land it, for a shell: ccdash commits nothing itself. */
	const commands = $derived(w ? landing(w) : []);
	const stamp = $derived(
		w ? `${w.changed}:${w.untracked}:${w.ahead}:${w.changed_at}:${w.missing}` : ''
	);
	/** The copy of it on the machine you sit at, where it travels; else itself. */
	const near = $derived(
		(w?.unit && store.copies.find((c) => c.unit === w.unit && c.host === live.here)) || w
	);
	let doing = $state(false);

	/** Asks its machine for something, and says what came of it. */
	async function ask(call: () => Promise<{ message: string }>, say = true) {
		doing = true;
		try {
			const { message } = await call();
			if (say) told.say(message);
			void store.load();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else told.say(e instanceof ApiError || e instanceof Error ? e.message : String(e), true);
		} finally {
			doing = false;
		}
	}
	const cannotShow = (c: Copy) =>
		!live.connected(c.host)
			? `${c.host} is offline`
			: !live.features(c.host).folder
				? `${c.host} cannot open folders yet: its ccdash is older, or it has no desktop`
				: undefined;
	const manage = $derived(access.why('worktrees:manage'));
	const reveal = $derived(
		near && {
			about: `In the file manager of ${near.host}`,
			why:
				manage ??
				cannotShow(near) ??
				(live.features(near.host).worktree_files
					? undefined
					: `${near.host} cannot show a single file yet: its ccdash is older`),
			run: (file: string) => void ask(() => showWorktree(near.host, near.path, file), false)
		}
	);

	function land() {
		if (!commands.length) return;
		if (!runner?.able()) return void copyAndSay(commands.join('\n'), `Commands to land ${w?.name}`);
		dock.wide = false;
		runner.run(commands);
	}

	function menu(): Menu | null {
		if (!w) return null;
		const it = w;
		const ways: MenuItem[] = [];
		if (it.tried)
			ways.push({
				id: 'back',
				label: 'Put it back',
				about: "Its files leave the repository's own checkout again",
				icon: Undo2Icon,
				why: manage,
				run: () => void ask(() => putBackWorktree(it.host, it.path))
			});
		else if (tryable(it))
			ways.push({
				id: 'try',
				label: 'Try it here',
				about: `Its changes in the repository's own checkout on ${it.host}, following it`,
				icon: FlaskConicalIcon,
				why: manage,
				run: () => void ask(() => tryWorktree(it.host, it.path))
			});
		if (commands.length)
			ways.push({
				id: 'copy-landing',
				label: 'Copy the commands that land it',
				icon: GitMergeIcon,
				run: () => void copyAndSay(commands.join('\n'), `Commands to land ${it.name}`)
			});
		return {
			label: it.name,
			groups: [
				[
					{
						id: 'page',
						label: 'Open its page',
						icon: FolderGitIcon,
						run: () => void goto(worktreeHref(it))
					},
					{
						id: 'shell',
						label: 'Open a shell in it',
						icon: SquareTerminalIcon,
						why: access.why('shells:use'),
						run: () => pane.show(s.id, 'terminal', it.path)
					}
				],
				ways,
				[
					copyPath(it.path),
					{
						id: 'copy-branch',
						label: 'Copy the branch',
						about: it.branch ?? it.head,
						icon: GitBranchIcon,
						run: () => void copyAndSay(it.branch ?? it.head, 'Branch')
					},
					copyLink(worktreeHref(it))
				],
				[
					{
						id: 'restart',
						label: 'Start the review over',
						about: 'Nothing is seen, no remark is left',
						icon: RotateCcwIcon,
						run: () => reviewOf(it.host, it.path).restart()
					}
				]
			]
		};
	}
</script>

{#if store.hosts === null}
	<p class="p-3 text-sm text-muted-foreground">
		{store.failed ? 'The worktrees could not be loaded.' : 'Loading…'}
	</p>
{:else if !w}
	<p class="p-3 text-sm text-muted-foreground" data-testid="pane-no-worktree">
		This session works in no worktree on {s.host}. One appears here when it makes or enters one;
		what it changes in a base checkout is not followed.
	</p>
{:else}
	<div class="flex shrink-0 flex-col gap-1 border-b px-3 py-2">
		<div class="flex min-w-0 items-start gap-2">
			{#if options.length > 1}
				<div
					class="flex min-w-0 flex-wrap gap-1"
					role="tablist"
					aria-label="Worktrees of this session"
				>
					{#each options as o (o.path)}
						<button
							type="button"
							role="tab"
							aria-selected={o.path === w.path}
							class={cn(
								'inline-flex max-w-full items-center gap-1 rounded-full border px-2 py-0.5 text-xs',
								o.path === w.path ? 'bg-sidebar-accent font-medium' : 'text-muted-foreground'
							)}
							title={o.path}
							onclick={() => ontarget(o.path)}
						>
							<span class="truncate"
								>{o.project && o.project !== s.project ? `${o.project} · ` : ''}{o.name}</span
							>
						</button>
					{/each}
				</div>
			{:else}
				<a
					class="min-w-0 truncate pt-0.5 text-sm font-semibold hover:underline"
					href={worktreeHref(w)}
					title={w.path}>{w.name}</a
				>
			{/if}
			<span class="ml-auto flex shrink-0 items-center gap-0.5">
				{#if near}
					<Button
						variant="ghost"
						size="xs"
						needs="worktrees:manage"
						disabled={doing || Boolean(cannotShow(near))}
						title={cannotShow(near) ?? `Opens ${near.path} in the file manager of ${near.host}`}
						data-testid="worktree-folder"
						onclick={() => ask(() => showWorktree(near.host, near.path), false)}
						><FolderOpenIcon /> Folder</Button
					>
				{/if}
				<MoreButton label="Actions for {w.name}" {menu} />
			</span>
		</div>
		<p class="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
			{#if stand}<span class={stand.tone === 'secondary' ? '' : 'text-foreground'}
					>{stand.text}</span
				>{/if}
			{#if w.tried}<span
					class="font-medium text-working"
					title="Its changes are in the repository's own checkout now and follow it">tried</span
				>{/if}
			{#if w.branch !== w.name}<span class="inline-flex min-w-0 items-center gap-0.5"
					><GitBranchIcon class="size-3 shrink-0" /><span class="truncate font-mono"
						>{w.branch ?? `${w.head} (detached)`}</span
					></span
				>{/if}
			{#if w.behind}<span>{w.behind} behind {w.base ?? 'the base checkout'}</span>{/if}
			<span class="truncate">{w.project ?? 'workspace root'} on {w.host}</span>
			{#if w.changed_at}<span>changed {fmtDuration(Math.max(0, live.now - w.changed_at))} ago</span
				>{/if}
			{#if sync?.text}<span title={sync.detail ?? undefined}>{sync.text}</span>{/if}
		</p>
	</div>
	{#if w.missing}
		<p class="p-3 text-sm text-muted-foreground">Its directory is gone; git still lists it.</p>
	{:else}
		<Review
			host={w.host}
			path={w.path}
			name={w.name}
			{stamp}
			watch={busy(s)}
			large={dock.wide}
			session={s}
			sheet={shell.aside === 'over'}
			reveal={reveal ?? undefined}
			onlarge={() => {
				if (!dock.wide) dock.show('changes');
				dock.wide = !dock.wide;
			}}
			onwords={() => {
				dock.wide = false;
				compose.focus();
			}}
		>
			{#snippet end({ seen })}
				{#if commands.length}
					<Button
						variant={seen ? 'default' : 'outline'}
						size="xs"
						data-testid="worktree-land"
						title={runner?.able()
							? 'Its commands go to the terminal, each put at the prompt for you to change and send'
							: 'Copies the commands that commit it, merge it and remove the worktree'}
						onclick={land}
						><GitMergeIcon /> {runner?.able() ? 'Land it…' : 'Copy what lands it'}</Button
					>
				{/if}
			{/snippet}
		</Review>
	{/if}
	{#if removable(w) && !busy(s)}
		<div class="flex items-center gap-2 border-t px-3 py-1.5 text-xs text-muted-foreground">
			Nothing is lost with it any more.
			<Button
				variant="outline"
				size="xs"
				class="ml-auto"
				needs="worktrees:manage"
				disabled={doing || !live.connected(w.host)}
				onclick={() => ask(() => removeWorktree(w.host, w.path))}
				><Trash2Icon /> Remove the worktree</Button
			>
		</div>
	{/if}
{/if}
