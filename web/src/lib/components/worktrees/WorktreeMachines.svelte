<script lang="ts">
	// The worktrees by machine: what each machine holds (how many, how much
	// of it is work, their size), how its worktree units stand in the sync
	// (in step, moving, conflicts, kept after a removal), and its copies one
	// per line. Built to stay readable with many worktrees: the area's
	// search and filters narrow every machine at once, a machine lists what
	// needs a look first and the rest behind "Show all", and it folds to
	// its line of figures. Below, where worktrees travel, their units as
	// Workspace › Units shows them.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import type { UnitState } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import SearchBox from '#lib/components/data-table/SearchBox.svelte';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import UnitTable from '#lib/components/workspace/UnitTable.svelte';
	import { fmtBytes, fmtDuration, fmtStamp, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { folded, hasWords, searchWords } from '#lib/match.js';
	import { cn } from '#lib/utils.js';
	import { bundleOf } from '#lib/workspace.js';
	import { useSyncView, useWorktrees } from '#lib/worktrees.svelte.js';
	import {
		machineChips,
		passesFilters,
		removable,
		repoKey,
		standing,
		taskStates,
		tasksOf,
		worktreeHref,
		type Copy,
		type MachineChip,
		type TaskFacts
	} from '#lib/worktrees.js';
	import WorktreeFilters from './WorktreeFilters.svelte';

	let {
		ws = null,
		hosts = [],
		search = $bindable(''),
		repos = $bindable([]),
		states = $bindable([])
	}: {
		/** Only these workspaces'; null or empty for all. */
		ws?: string[] | null;
		/** Only these machines; none is any. */
		hosts?: string[];
		search?: string;
		/** The chosen repositories (`<workspace>/<project>`); none is any. */
		repos?: string[];
		/** The chosen states (`TaskState`); none is any. */
		states?: string[];
	} = $props();

	const MOVING: UnitState[] = ['ahead', 'behind', 'merging', 'seeding', 'creating'];
	/** Lines a machine shows before "Show all". */
	const FIRST = 8;

	const store = useWorktrees();
	const sync = useSyncView();

	/** Machines folded to their line of figures, and those listing everything. */
	let closed = $state<Record<string, boolean>>({});
	let whole = $state<Record<string, boolean>>({});

	const inWs = (workspace: string) => !ws?.length || ws.includes(workspace);
	// NOTE: a workspace is a bundle in the sync's unit ids, as on the Workspace page
	const units = $derived(
		(sync.view?.units ?? []).filter((u) => u.kind === 'worktree' && inWs(bundleOf(u.unit)))
	);
	const words = $derived(searchWords(search));

	/** Every task of the scope with what the filters go by. */
	const facts = $derived(
		tasksOf(store.copies)
			.filter((t) => inWs(t.workspace))
			.filter((t) => !hosts.length || t.copies.some((c) => hosts.includes(c.host)))
			.map((t): TaskFacts & { chips: MachineChip[] } => ({
				t,
				repo: repoKey(t),
				states: taskStates(
					t,
					t.sessions.some((id) => {
						const s = live.sessions.get(id);
						return !!s && s.activity !== 'gone';
					})
				),
				chips: machineChips(t)
			}))
	);
	/** The copies that pass the filters and the search, with their chip. */
	const passing = $derived.by(() => {
		const out: Record<string, MachineChip | null> = {};
		for (const f of facts) {
			if (!passesFilters(f, repos, states)) continue;
			for (const c of f.t.copies) {
				const text = folded([c.name, c.branch ?? c.head, f.repo].join(' '));
				if (words.length && !hasWords(text, words)) continue;
				out[`${c.host}:${c.path}`] = f.chips.find((chip) => chip.host === c.host) ?? null;
			}
		}
		return out;
	});

	/** What needs a look comes first: conflicts, a kept copy, a missing
	 * directory, work to land; then the newest change. */
	const urgency = (c: Copy) =>
		c.sync?.conflicts
			? 0
			: c.sync?.removed_on && c.sync.copy
				? 1
				: c.missing
					? 2
					: removable(c)
						? 4
						: 3;

	type Machine = {
		host: string;
		at: number;
		connected: boolean;
		/** Every worktree of the scope on it. */
		total: number;
		/** Those passing the filters and the search, what needs a look first. */
		copies: Copy[];
		work: number;
		bytes: number;
		/** Its worktree units by how they stand; null where nothing travels. */
		sync: { units: number; inStep: number; moving: number; conflicts: number; kept: number } | null;
	};

	const machines = $derived.by((): Machine[] =>
		(store.hosts ?? [])
			.filter((h) => !hosts.length || hosts.includes(h.host))
			.map((h) => {
				const mine = h.worktrees
					.filter((w) => inWs(w.workspace))
					.map((w): Copy => ({ ...w, host: h.host, at: h.at }));
				const copies = mine
					.filter((c) => `${c.host}:${c.path}` in passing)
					.sort((a, b) => urgency(a) - urgency(b) || b.changed_at - a.changed_at);
				const seen = units
					.map((u) => u.hosts[h.host])
					.filter((s): s is NonNullable<typeof s> => !!s);
				return {
					host: h.host,
					at: h.at,
					connected: live.connected(h.host),
					total: mine.length,
					copies,
					work: mine.filter((c) => !removable(c)).length,
					bytes: mine.reduce((sum, c) => sum + (c.size ?? 0), 0),
					sync: sync.view
						? {
								units: seen.length,
								inStep: seen.filter((s) => s.state === 'in_step').length,
								moving: seen.filter((s) => MOVING.includes(s.state)).length,
								conflicts: seen.reduce((sum, s) => sum + s.conflicts.length, 0),
								kept: mine.filter((c) => c.sync?.removed_on && c.sync.copy).length
							}
						: null
				};
			})
			.sort((a, b) => a.host.localeCompare(b.host))
	);
	const narrowed = $derived(words.length > 0 || repos.length > 0 || states.length > 0);
</script>

<div class="@container flex min-w-0 flex-col gap-4" data-testid="worktree-machines">
	<div class="flex flex-wrap items-center gap-2">
		<SearchBox bind:value={search} hint="Search names, branches, repositories" />
		<WorktreeFilters {facts} bind:repos bind:states />
	</div>
	{#if store.hosts === null}
		<p class="text-sm text-muted-foreground">
			{store.failed ? 'The worktrees could not be loaded.' : 'Loading…'}
		</p>
	{:else if !machines.length}
		<p class="text-sm text-muted-foreground">No machine has reported its worktrees.</p>
	{:else}
		<div class="grid grid-cols-1 items-start gap-3 @5xl:grid-cols-2">
			{#each machines as m (m.host)}
				{@const open = !closed[m.host]}
				{@const listed = whole[m.host] ? m.copies : m.copies.slice(0, FIRST)}
				<section
					class="flex min-w-0 flex-col rounded-lg border bg-card"
					data-testid="worktree-machine"
					data-host={m.host}
				>
					<header class="flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2">
						<button
							type="button"
							class="inline-flex items-center gap-1 font-semibold"
							aria-expanded={open}
							title={open ? 'Fold to its figures' : 'Show its worktrees'}
							onclick={() => (closed[m.host] = open)}
						>
							<ChevronDownIcon
								class={cn(
									'size-4 text-muted-foreground transition-transform',
									!open && '-rotate-90'
								)}
								aria-hidden="true"
							/>
							{m.host}
						</button>
						{#if !m.connected}
							<span class="text-xs text-muted-foreground">offline, as of {fmtStamp(m.at)}</span>
						{/if}
						<span class="text-sm text-muted-foreground">
							{narrowed ? `${m.copies.length} of ` : ''}{plural(m.total, 'worktree')}{m.work
								? ` · ${m.work} with work`
								: ''}{m.bytes ? ` · ${fmtBytes(m.bytes)}` : ''}
						</span>
						<span class="ml-auto flex flex-wrap items-center gap-x-3 text-xs text-muted-foreground">
							{#if m.sync}
								<span>{m.sync.inStep} of {m.sync.units} in step</span>
								{#if m.sync.moving}
									<span class="text-[var(--working)]">{m.sync.moving} moving</span>
								{/if}
								{#if m.sync.conflicts}
									<span class="text-destructive">{plural(m.sync.conflicts, 'conflict')}</span>
								{/if}
								{#if m.sync.kept}<span>{m.sync.kept} kept after removal</span>{/if}
							{/if}
							<a class="hover:underline" href="/machines/{encodeURIComponent(m.host)}">its page</a>
						</span>
					</header>
					{#if open}
						{#if !m.copies.length}
							<p class="border-t px-3 py-2 text-sm text-muted-foreground">
								{m.total
									? 'None passes the search and the filters.'
									: 'No worktree on this machine.'}
							</p>
						{:else}
							<ul class="flex min-w-0 flex-col border-t px-3 text-sm">
								{#each listed as c (c.path)}
									{@const s = standing(c)}
									{@const chip = passing[`${c.host}:${c.path}`]}
									<li
										class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 border-t py-1 first:border-t-0"
									>
										<FolderGitIcon
											class="size-3.5 shrink-0 text-muted-foreground"
											aria-hidden="true"
										/>
										<a
											class="min-w-0 truncate font-medium hover:underline"
											href={worktreeHref(c)}
											title={c.path}><Highlight text={c.name} {words} /></a
										>
										<span class="truncate text-xs text-muted-foreground"
											><Highlight text={repoKey(c)} {words} /></span
										>
										<span class="ml-auto flex shrink-0 items-center gap-2">
											{#if chip}
												<span
													class="inline-flex items-center gap-1 text-xs text-muted-foreground"
													title={chip.title}
												>
													<i
														class={cn(
															'inline-block size-1.5 rounded-full',
															chip.dot,
															chip.busy && 'animate-pulse'
														)}
														aria-hidden="true"
													></i>
													{chip.label}
												</span>
											{/if}
											<Badge variant={s.tone}>{s.text}</Badge>
											<span class="w-16 text-right text-xs text-muted-foreground tabular-nums"
												>{c.missing || !c.changed_at
													? '—'
													: fmtDuration(Math.max(0, live.now - c.changed_at))}</span
											>
											<span class="w-14 text-right text-xs text-muted-foreground tabular-nums"
												>{c.size !== null ? fmtBytes(c.size) : '—'}</span
											>
										</span>
									</li>
								{/each}
							</ul>
							{#if m.copies.length > FIRST}
								<Button
									variant="ghost"
									size="xs"
									class="m-1 self-start"
									data-testid="machine-more"
									onclick={() => (whole[m.host] = !whole[m.host])}
								>
									{whole[m.host]
										? `Show the first ${FIRST}`
										: `Show all ${m.copies.length} (${m.copies.length - FIRST} more)`}
								</Button>
							{/if}
						{/if}
					{/if}
				</section>
			{/each}
		</div>
		{#if sync.view && units.length}
			<UnitTable
				{units}
				hosts={sync.view.hosts.filter((h) => h.status && (!hosts.length || hosts.includes(h.host)))}
			/>
		{/if}
	{/if}
</div>
