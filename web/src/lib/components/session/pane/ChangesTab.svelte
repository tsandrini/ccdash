<script lang="ts">
	// The pane's Changes tab: the worktree the session works in (a pick
	// among them when there are several), where it stands, and its changed
	// files as they change, with the session's brake beside them: what it is
	// doing now, Interrupt and Kill. Land it sends the lines that land the
	// worktree to the Terminal tab.
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import Clock from '#lib/components/app/Clock.svelte';
	import SessionActions from '#lib/components/app/SessionActions.svelte';
	import StateBadge from '#lib/components/app/StateBadge.svelte';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import StateChip from '#lib/components/workspace/StateChip.svelte';
	import TryButton from '#lib/components/worktrees/TryButton.svelte';
	import WorktreeChanges from '#lib/components/worktrees/WorktreeChanges.svelte';
	import { fmtDuration, toolTitle } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { PaneProps } from '#lib/pane.svelte.js';
	import { useRunner } from '#lib/run.svelte.js';
	import { busy, shown } from '#lib/session.js';
	import { cn } from '#lib/utils.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { landing, sessionWorktrees, standing, syncNote, worktreeHref } from '#lib/worktrees.js';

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
	/** What the machine said to Try it here or Put it back. */
	let said = $state<{ text: string; refused: boolean } | null>(null);
	/** The lines that land it, for a shell: ccdash commits nothing itself. */
	const commands = $derived(w ? landing(w) : []);
	const stamp = $derived(
		w ? `${w.changed}:${w.untracked}:${w.ahead}:${w.changed_at}:${w.missing}` : ''
	);
</script>

<div class="flex min-w-0 flex-col gap-3">
	{#if s.activity !== 'gone'}
		<div
			class="flex flex-wrap items-center gap-x-2 gap-y-1.5 rounded-lg border bg-muted/40 px-2.5 py-2"
			data-testid="pane-brake"
		>
			<StateBadge activity={shown(s)} />
			{#if s.activity === 'working'}
				{#if s.tool}
					<span class="min-w-0 flex-1 truncate text-xs {s.tool.description ? '' : 'font-mono'}"
						>{toolTitle(s.tool)}</span
					>
					<Clock since={s.tool.started_at} class="text-xs" />
				{:else}
					<span class="flex-1 text-xs text-muted-foreground">thinking</span>
				{/if}
			{:else if s.activity === 'permission'}
				<span class="min-w-0 flex-1 truncate font-mono text-xs">{s.waiting_for ?? ''}</span>
			{:else}
				<span class="flex-1 text-xs text-muted-foreground"
					>for {fmtDuration(Math.max(0, live.now - s.activity_since))}</span
				>
			{/if}
			<SessionActions
				session={s}
				pin={['interrupt', 'kill']}
				omit={['rename', 'open', 'resolve', 'keep', 'continue', 'switch', 'forget']}
			/>
		</div>
	{/if}

	{#if store.hosts === null}
		<p class="text-sm text-muted-foreground">
			{store.failed ? 'The worktrees could not be loaded.' : 'Loading…'}
		</p>
	{:else if !w}
		<p class="text-sm text-muted-foreground" data-testid="pane-no-worktree">
			This session works in no worktree on {s.host}. One appears here when it makes or enters one;
			what it changes in a base checkout is not followed.
		</p>
	{:else}
		{#if options.length > 1}
			<div class="flex flex-wrap gap-1" role="tablist" aria-label="Worktrees of this session">
				{#each options as o (o.path)}
					<button
						type="button"
						role="tab"
						aria-selected={o.path === w.path}
						class={cn(
							'inline-flex max-w-full items-center gap-1 rounded-full border px-2 py-0.5 text-xs',
							o.path === w.path && 'bg-sidebar-accent font-medium'
						)}
						title={o.path}
						onclick={() => ontarget(o.path)}
					>
						<FolderGitIcon class="size-3 shrink-0" aria-hidden="true" />
						<span class="truncate">{o.project ? `${o.project} · ` : ''}{o.name}</span>
					</button>
				{/each}
			</div>
		{/if}
		<header class="flex min-w-0 flex-col gap-0.5">
			<span class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
				<!-- NOTE: the name keeps some room; what does not fit beside it goes below -->
				<span class="flex min-w-32 flex-1 items-center gap-2">
					<FolderGitIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
					<a class="truncate font-medium hover:underline" href={worktreeHref(w)} title={w.path}
						>{w.name}</a
					>
				</span>
				{#if stand}<Badge variant={stand.tone} class="shrink-0">{stand.text}</Badge>{/if}
				<TryButton
					{w}
					size="xs"
					onsaid={(message, refused) => {
						said = { text: message, refused };
						store.load();
					}}
				/>
				{#if commands.length && runner?.able()}
					<Button
						variant="outline"
						size="xs"
						class="shrink-0"
						data-testid="pane-land"
						needs="shells:use"
						title="Its commands go to the Terminal tab, each put at the prompt for you to change and send"
						onclick={() => runner.run(commands)}>Land it…</Button
					>
				{/if}
			</span>
			<span class="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
				<span class="truncate">{[w.workspace, w.project ?? 'workspace root'].join(' · ')}</span>
				<span class="inline-flex min-w-0 items-center gap-0.5">
					<GitBranchIcon class="size-3 shrink-0" aria-label="branch" />
					<span class="truncate font-mono">{w.branch ?? `${w.head} (detached)`}</span>
				</span>
				{#if w.behind}<span>{w.behind} behind {w.base ?? 'the base checkout'}</span>{/if}
				{#if sync}
					<span class="inline-flex items-center gap-1" title={sync.detail ?? undefined}>
						{#if sync.state}<StateChip state={sync.state} detail={sync.detail} />{/if}
						{sync.text}
					</span>
				{/if}
			</span>
		</header>
		{#if said}
			<p
				class={cn('text-xs', said.refused ? 'text-destructive' : 'text-muted-foreground')}
				role={said.refused ? 'alert' : 'status'}
				data-testid="pane-tryout-said"
			>
				{said.text}
			</p>
		{:else if w.tried}
			<p class="text-xs text-muted-foreground">
				Tried: its changes are in the repository's own checkout now and follow it.
			</p>
		{/if}
		{#if w.missing}
			<p class="text-sm text-muted-foreground">Its directory is gone; git still lists it.</p>
		{:else}
			<WorktreeChanges host={w.host} path={w.path} {stamp} watch={busy(s)} />
		{/if}
	{/if}
</div>
