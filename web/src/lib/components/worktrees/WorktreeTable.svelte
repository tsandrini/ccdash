<script lang="ts">
	// Worktrees as tasks: one row per worktree with its copies on the
	// machines as chips, what it holds, the sessions around it, its last
	// change and size; a search, state filters and sorting; and what can be
	// done with one or with several picked rows (remove where nothing is
	// lost, bring a removed one back, take it out of the sync or let it
	// travel). Narrowed to a workspace, a project or a machine by the caller.
	import { MediaQuery } from 'svelte/reactivity';
	import ArrowDownIcon from '@lucide/svelte/icons/arrow-down';
	import ArrowUpIcon from '@lucide/svelte/icons/arrow-up';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import type { Session } from '#lib/api/types.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { removeWorktree, workspaceUnitOp } from '#lib/api/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { fmtBytes, fmtDuration, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { label, shown } from '#lib/session.js';
	import { cn, copyText } from '#lib/utils.js';
	import { useSyncView, useWorktrees } from '#lib/worktrees.svelte.js';
	import {
		holdsWork,
		landing,
		machineChips,
		removable,
		standing,
		tasksOf,
		worktreeHref,
		type Copy,
		type MachineChip,
		type Standing,
		type Task
	} from '#lib/worktrees.js';

	let {
		ws = null,
		project = undefined,
		host = null,
		repo = ''
	}: {
		/** Only these workspaces'; null or empty for all. */
		ws?: string[] | null;
		/** Only this project's; null is the workspace root's own repository,
		 * undefined every project. */
		project?: string | null;
		/** Only those with a copy on this machine, read as that copy. */
		host?: string | null;
		/** Only this repository's (`<workspace>/<project>`), as the area's
		 * own filter picks it. */
		repo?: string;
	} = $props();

	type Filter = 'all' | 'work' | 'clean' | 'kept' | 'conflicts' | 'orphan';
	const FILTERS: { id: Filter; label: string; title: string }[] = [
		{ id: 'all', label: 'All', title: 'Every worktree' },
		{ id: 'work', label: 'Has work', title: 'Changed or new files, or commits to land' },
		{ id: 'clean', label: 'Nothing of its own', title: 'Nothing is lost with it' },
		{ id: 'kept', label: 'Kept after removal', title: 'Removed on one machine, kept on another' },
		{ id: 'conflicts', label: 'Conflicts', title: 'Conflicts open between machines' },
		{ id: 'orphan', label: 'No session', title: 'No running session works in it' }
	];
	type SortKey = 'name' | 'repo' | 'holds' | 'changed' | 'size';
	const COLUMNS: { key: SortKey; label: string; right?: boolean }[] = [
		{ key: 'name', label: 'Worktree' },
		{ key: 'repo', label: 'Repository' },
		{ key: 'holds', label: 'Holds' },
		{ key: 'changed', label: 'Last change', right: true },
		{ key: 'size', label: 'Size', right: true }
	];

	const store = useWorktrees();
	const sync = useSyncView();
	/** Room for the rows as a table; cards below it. */
	const wide = new MediaQuery('(min-width: 768px)');

	let filter = $state<Filter>('all');
	let query = $state('');
	let sortKey = $state<SortKey>('changed');
	let desc = $state(true);
	let picked = $state<Record<string, boolean>>({});
	let busy = $state(false);
	let error = $state('');
	let note = $state('');
	let confirming = $state<{ rows: Row[]; op: 'remove' | 'ignore' } | null>(null);

	type Row = {
		t: Task;
		/** The copy the figures are of: the picked machine's, else the lead. */
		w: Copy;
		stand: Standing;
		chips: MachineChip[];
		sessions: Session[];
		/** Sessions around it that the panel no longer lists. */
		gone: number;
		repo: string;
		/** The copy a removal is asked of: one that can go, on a machine that is on. */
		goes: Copy | null;
		travels: boolean;
		removed: boolean;
		haystack: string;
	};

	const repoOf = (t: Task) => `${t.workspace}/${t.project ?? '.'}`;

	const rows = $derived.by((): Row[] => {
		const view = sync.view;
		return tasksOf(store.copies)
			.filter((t) => !ws?.length || ws.includes(t.workspace))
			.filter((t) => project === undefined || (t.project ?? null) === project)
			.filter((t) => !host || t.copies.some((c) => c.host === host))
			.filter((t) => !repo || repoOf(t) === repo)
			.map((t): Row => {
				const w = (host && t.copies.find((c) => c.host === host)) || t.lead;
				const unit = (t.unit && view?.units.find((u) => u.unit === t.unit)) || null;
				const removal = (t.unit && view?.removed[t.unit]) || null;
				const chips = machineChips(t, unit, removal);
				const known = t.sessions.map((id) => live.sessions.get(id));
				const sessions = known.filter((s): s is Session => !!s && s.activity !== 'gone');
				return {
					t,
					w,
					stand: standing(w),
					chips,
					sessions,
					gone: known.length - sessions.length,
					repo: repoOf(t),
					goes:
						!holdsWork(t) || removable(w)
							? ([w, ...t.copies].find((c) => removable(c) && live.connected(c.host)) ?? null)
							: null,
					travels: t.copies.some((c) => c.sync?.travels && !c.sync.removed_on),
					removed: Boolean(removal) || t.kept,
					haystack: [
						t.name,
						t.workspace,
						t.project ?? '',
						w.branch ?? w.head,
						...t.copies.map((c) => c.host),
						...chips.map((c) => c.label),
						...sessions.map(label)
					]
						.join(' ')
						.toLowerCase()
				};
			});
	});

	/** Whether a row belongs under a state filter. */
	function under(r: Row, f: Filter): boolean {
		switch (f) {
			case 'work':
				return holdsWork(r.t);
			case 'clean':
				return !holdsWork(r.t);
			case 'kept':
				return r.t.kept;
			case 'conflicts':
				return r.t.conflicts > 0;
			case 'orphan':
				return !r.sessions.length;
			default:
				return true;
		}
	}

	function passes(r: Row): boolean {
		const q = query.trim().toLowerCase();
		if (q && !q.split(/\s+/).every((word) => r.haystack.includes(word))) return false;
		return under(r, filter);
	}

	const weight = (w: Copy) => w.changed + w.untracked + (w.ahead ?? 0);

	const visible = $derived.by(() => {
		const list = rows.filter(passes);
		const dir = desc ? -1 : 1;
		const byName = (a: Row, b: Row) => a.t.name.localeCompare(b.t.name);
		list.sort((a, b) => {
			let c = 0;
			switch (sortKey) {
				case 'name':
					c = byName(a, b);
					break;
				case 'repo':
					c = a.repo.localeCompare(b.repo) || byName(a, b);
					break;
				case 'holds':
					c = weight(a.w) - weight(b.w) || byName(b, a);
					break;
				case 'changed':
					c = a.t.changedAt - b.t.changedAt;
					break;
				case 'size':
					c = (a.w.size ?? 0) - (b.w.size ?? 0);
					break;
			}
			return c * dir;
		});
		return list;
	});

	const counts = $derived(
		Object.fromEntries(
			FILTERS.map((f) => [f.id, rows.filter((r) => under(r, f.id)).length])
		) as Record<Filter, number>
	);

	function sortBy(key: SortKey) {
		if (sortKey === key) desc = !desc;
		else {
			sortKey = key;
			// figures and times read best largest first; names as listed
			desc = key === 'holds' || key === 'changed' || key === 'size';
		}
	}

	const chosen = $derived(visible.filter((r) => picked[r.t.key]));
	const allPicked = $derived(visible.length > 0 && chosen.length === visible.length);
	const canGo = $derived(chosen.filter((r) => r.goes));
	const canIgnore = $derived(chosen.filter((r) => r.t.unit && r.travels));

	function pickAll(on: boolean) {
		picked = on ? Object.fromEntries(visible.map((r) => [r.t.key, true])) : {};
	}

	const failed = (e: unknown) => {
		if (e instanceof Unauthorized) live.needToken = true;
		return e instanceof Error ? e.message : String(e);
	};

	/** Runs one call per row; says what went and what was refused. */
	async function each(list: Row[], done: string, call: (r: Row) => Promise<unknown>) {
		busy = true;
		error = '';
		note = '';
		const refused: string[] = [];
		let ok = 0;
		for (const r of list) {
			try {
				await call(r);
				ok++;
			} catch (e) {
				refused.push(`${r.t.name}: ${failed(e)}`);
			}
		}
		busy = false;
		confirming = null;
		picked = {};
		if (ok) note = `${plural(ok, 'worktree')} ${done}.`;
		error = refused.join(' · ');
		store.load();
	}

	const remove = (list: Row[]) =>
		each(list, 'removed', (r) => removeWorktree(r.goes!.host, r.goes!.path));
	const unitOp = (list: Row[], op: 'include' | 'ignore', done: string) =>
		each(list, done, (r) => workspaceUnitOp(r.t.unit!, { op, host: null, value: null }));

	async function copyLanding(r: Row) {
		const ok = await copyText(landing(r.w).join('\n'));
		note = ok ? `The commands that land ${r.t.name} are on the clipboard.` : '';
		error = ok ? '' : 'The browser refused the clipboard.';
	}

	// The outcome shows for a moment.
	$effect(() => {
		if (!(error || note)) return;
		const timer = setTimeout(() => {
			error = '';
			note = '';
		}, 8000);
		return () => clearTimeout(timer);
	});

	const ago = (at: number) => (at ? `${fmtDuration(Math.max(0, live.now - at))} ago` : '—');
	const DOT: Record<string, string> = {
		permission: 'bg-permission',
		your_turn: 'bg-your-turn',
		working: 'bg-working animate-pulse',
		parked: 'bg-parked',
		idle: 'bg-idle',
		finished: 'bg-your-turn opacity-70',
		gone: 'bg-idle opacity-60'
	};
</script>

{#snippet chipsOf(r: Row)}
	<div class="flex flex-wrap gap-1">
		{#each r.chips as c (c.host)}
			<svelte:element
				this={c.copy ? 'a' : 'span'}
				href={c.copy ? worktreeHref(c.copy) : undefined}
				class={cn(
					'inline-flex max-w-44 items-center gap-1 rounded-full border px-1.5 py-0.5 text-[11px] text-muted-foreground',
					c.copy ? 'hover:bg-accent/40 hover:text-foreground' : 'border-dashed',
					!live.connected(c.host) && 'opacity-60'
				)}
				title="{c.title}{live.connected(c.host) ? '' : ' · offline'}"
				data-testid="worktree-chip"
			>
				<i
					class={cn(
						'inline-block size-1.5 shrink-0 rounded-full',
						c.dot,
						c.busy && 'animate-pulse'
					)}
					aria-hidden="true"
				></i>
				<span class="truncate">{c.host}</span>
				<span class="truncate text-foreground/80">{c.label}</span>
			</svelte:element>
		{/each}
	</div>
{/snippet}

{#snippet sessionsOf(r: Row)}
	{#if r.sessions.length || r.gone}
		<div class="flex min-w-0 flex-col gap-0.5">
			{#each r.sessions.slice(0, 3) as s (s.id)}
				<a
					class="inline-flex min-w-0 items-center gap-1 text-xs hover:underline"
					href="/sessions/{s.id}"
					title="{label(s)} · {shown(s).replace('_', ' ')}"
				>
					<i class="inline-block size-1.5 shrink-0 rounded-full {DOT[shown(s)]}" aria-hidden="true"
					></i>
					<span class="truncate">{label(s)}</span>
				</a>
			{/each}
			{#if r.sessions.length > 3}
				<span class="text-xs text-muted-foreground">+{r.sessions.length - 3} more</span>
			{/if}
			{#if r.gone && !r.sessions.length}
				<span class="text-xs text-muted-foreground"
					>{r.gone === 1 ? 'its session is gone' : `${r.gone} sessions, gone`}</span
				>
			{/if}
		</div>
	{:else}
		<span class="text-xs text-muted-foreground">—</span>
	{/if}
{/snippet}

{#snippet actionsOf(r: Row)}
	{@const commands = landing(r.w)}
	<DropdownMenu.Root>
		<DropdownMenu.Trigger>
			{#snippet child({ props })}
				<Button variant="ghost" size="icon-xs" aria-label="Actions for {r.t.name}" {...props}>
					<EllipsisIcon />
				</Button>
			{/snippet}
		</DropdownMenu.Trigger>
		<DropdownMenu.Content align="end" class="max-w-72">
			<DropdownMenu.Item>
				{#snippet child({ props })}
					<a href={worktreeHref(r.w)} {...props}>Open</a>
				{/snippet}
			</DropdownMenu.Item>
			{#if r.sessions.length}
				<DropdownMenu.Item>
					{#snippet child({ props })}
						<a href="/sessions/{r.sessions[0].id}" {...props}>Open its session</a>
					{/snippet}
				</DropdownMenu.Item>
			{/if}
			{#if commands.length}
				<DropdownMenu.Item onSelect={() => copyLanding(r)}>
					<span class="flex flex-col">
						<span>Copy the commands that land it</span>
						<span class="text-xs text-muted-foreground"
							>For your terminal: ccdash commits nothing</span
						>
					</span>
				</DropdownMenu.Item>
			{/if}
			{#if r.t.unit && r.removed}
				<DropdownMenu.Item disabled={busy} onSelect={() => unitOp([r], 'include', 'brought back')}>
					<span class="flex flex-col">
						<span>Bring it back</span>
						<span class="text-xs text-muted-foreground">The copies that are left travel again</span>
					</span>
				</DropdownMenu.Item>
			{:else if r.t.unit && r.travels}
				<DropdownMenu.Item onSelect={() => (confirming = { rows: [r], op: 'ignore' })}>
					Ignore for the sync…
				</DropdownMenu.Item>
			{:else if r.t.unit && live.hub?.features.worktree_sync}
				<DropdownMenu.Item disabled={busy} onSelect={() => unitOp([r], 'include', 'set to travel')}>
					Let it travel
				</DropdownMenu.Item>
			{/if}
			<DropdownMenu.Separator />
			<DropdownMenu.Item
				variant="destructive"
				disabled={!r.goes}
				onSelect={() => (confirming = { rows: [r], op: 'remove' })}
			>
				<span class="flex flex-col">
					<span>Remove…</span>
					{#if !r.goes}
						<span class="text-xs text-muted-foreground"
							>{holdsWork(r.t)
								? 'It holds work: land it or undo it first'
								: 'Its machine is offline'}</span
						>
					{/if}
				</span>
			</DropdownMenu.Item>
		</DropdownMenu.Content>
	</DropdownMenu.Root>
{/snippet}

<section class="flex flex-col gap-2" data-testid="worktree-table">
	<div class="flex flex-wrap items-center gap-2">
		<span class="text-xs text-muted-foreground" data-testid="worktree-count"
			>{visible.length} of {rows.length}</span
		>
		<Input
			bind:value={query}
			class="h-7 max-w-56 text-xs"
			placeholder="Search names, branches, machines"
			aria-label="Search worktrees"
		/>
		<div class="ml-auto flex flex-wrap items-center gap-1">
			{#each FILTERS as f (f.id)}
				{#if f.id === 'all' || counts[f.id] || filter === f.id}
					<button
						type="button"
						class={cn(
							'rounded-full border px-2 py-0.5 text-xs',
							filter === f.id && 'bg-sidebar-accent font-medium'
						)}
						aria-pressed={filter === f.id}
						title={f.title}
						onclick={() => (filter = f.id)}
						>{f.label}{f.id === 'all' ? '' : ` ${counts[f.id]}`}</button
					>
				{/if}
			{/each}
		</div>
	</div>

	{#if chosen.length}
		<div
			class="flex flex-wrap items-center gap-2 rounded-md border bg-muted/40 px-2.5 py-1.5 text-sm"
			data-testid="worktree-bulk"
		>
			<span class="font-medium">{chosen.length} picked</span>
			<Button
				variant="outline"
				size="xs"
				disabled={busy || !canGo.length}
				onclick={() => (confirming = { rows: canGo, op: 'remove' })}
			>
				Remove {canGo.length === chosen.length ? '' : `the ${canGo.length} that can go`}…
			</Button>
			{#if canIgnore.length}
				<Button
					variant="outline"
					size="xs"
					disabled={busy}
					onclick={() => (confirming = { rows: canIgnore, op: 'ignore' })}
				>
					Ignore {canIgnore.length === chosen.length ? '' : canIgnore.length} for the sync…
				</Button>
			{/if}
			{#if canGo.length < chosen.length}
				<span class="text-xs text-muted-foreground">
					{chosen.length - canGo.length} cannot go: work to land, or a machine that is offline.
				</span>
			{/if}
			<Button variant="ghost" size="xs" class="ml-auto" onclick={() => (picked = {})}>Clear</Button>
		</div>
	{/if}
	{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
	{#if note}<p class="text-sm text-muted-foreground" role="status">{note}</p>{/if}

	{#if store.hosts === null}
		<p class="text-sm text-muted-foreground">
			{store.failed ? 'The worktrees could not be loaded.' : 'Loading…'}
		</p>
	{:else if !rows.length}
		<p class="text-sm text-muted-foreground">
			No worktree here. A session makes one with the worktree tools or <code class="font-mono"
				>ccdash worktree new</code
			>.
		</p>
	{:else if !visible.length}
		<p class="text-sm text-muted-foreground">No worktree passes the filter.</p>
	{:else if wide.current}
		<div class="overflow-x-auto rounded-md border">
			<table class="w-full text-sm">
				<thead class="bg-muted/50 text-left text-xs text-muted-foreground">
					<tr>
						<th class="w-8 px-2 py-1.5">
							<Checkbox
								checked={allPicked}
								indeterminate={chosen.length > 0 && !allPicked}
								aria-label="Pick every worktree shown"
								onCheckedChange={(on) => pickAll(Boolean(on))}
							/>
						</th>
						{#each COLUMNS as c (c.key)}
							{#if c.key === 'changed'}
								<th class="px-2 py-1.5 font-medium">Sessions</th>
								<th class="px-2 py-1.5 font-medium">Machines</th>
							{/if}
							{#if c.key !== 'repo' || project === undefined}
								<th
									class={cn('px-2 py-1.5 font-medium', c.right && 'text-right')}
									aria-sort={sortKey === c.key ? (desc ? 'descending' : 'ascending') : undefined}
								>
									<button
										type="button"
										class="inline-flex items-center gap-1 hover:text-foreground"
										onclick={() => sortBy(c.key)}
									>
										{c.label}
										{#if sortKey === c.key}
											{#if desc}<ArrowDownIcon class="size-3" />{:else}<ArrowUpIcon
													class="size-3"
												/>{/if}
										{/if}
									</button>
								</th>
							{/if}
						{/each}
						<th class="w-8 px-2 py-1.5"><span class="sr-only">Actions</span></th>
					</tr>
				</thead>
				<tbody>
					{#each visible as r (r.t.key)}
						<tr class="border-t align-top hover:bg-muted/40" data-testid="worktree-row">
							<td class="px-2 py-1.5">
								<Checkbox
									checked={Boolean(picked[r.t.key])}
									aria-label="Pick {r.t.name}"
									onCheckedChange={(on) => (picked[r.t.key] = Boolean(on))}
								/>
							</td>
							<td class="max-w-64 px-2 py-1.5">
								<a
									href={worktreeHref(r.w)}
									class="flex min-w-0 items-center gap-1.5 font-medium hover:underline"
									title={r.w.path}
								>
									<FolderGitIcon
										class="size-3.5 shrink-0 text-muted-foreground"
										aria-hidden="true"
									/>
									<span class="truncate">{r.t.name}</span>
								</a>
								<span class="flex min-w-0 items-center gap-1 text-xs text-muted-foreground">
									<GitBranchIcon class="size-3 shrink-0" aria-label="branch" />
									<span class="truncate font-mono">{r.w.branch ?? `${r.w.head} (detached)`}</span>
									{#if r.w.behind}<span class="shrink-0">· {r.w.behind} behind</span>{/if}
								</span>
							</td>
							{#if project === undefined}
								<td class="px-2 py-1.5 text-xs">
									<a
										class="hover:underline"
										href="/projects/{encodeURIComponent(r.t.workspace)}{r.t.project
											? `/${encodeURIComponent(r.t.project)}`
											: ''}?tab=worktrees"
									>
										<span class="text-muted-foreground">{r.t.workspace}/</span>{r.t.project ?? '.'}
									</a>
								</td>
							{/if}
							<td class="px-2 py-1.5">
								<Badge variant={r.stand.tone} class="whitespace-nowrap">{r.stand.text}</Badge>
							</td>
							<td class="max-w-52 px-2 py-1.5">{@render sessionsOf(r)}</td>
							<td class="px-2 py-1.5">{@render chipsOf(r)}</td>
							<td
								class="px-2 py-1.5 text-right text-xs whitespace-nowrap text-muted-foreground tabular-nums"
								>{ago(r.t.changedAt)}</td
							>
							<td
								class="px-2 py-1.5 text-right text-xs whitespace-nowrap text-muted-foreground tabular-nums"
								>{r.w.size !== null ? fmtBytes(r.w.size) : '—'}</td
							>
							<td class="px-2 py-1.5">{@render actionsOf(r)}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{:else}
		<ul class="flex flex-col gap-2">
			{#each visible as r (r.t.key)}
				<li class="flex min-w-0 flex-col gap-1.5 rounded-lg border bg-card p-3 text-sm">
					<span class="flex min-w-0 items-center gap-2">
						<Checkbox
							checked={Boolean(picked[r.t.key])}
							aria-label="Pick {r.t.name}"
							onCheckedChange={(on) => (picked[r.t.key] = Boolean(on))}
						/>
						<a class="truncate font-medium hover:underline" href={worktreeHref(r.w)}>{r.t.name}</a>
						<Badge variant={r.stand.tone} class="ml-auto shrink-0">{r.stand.text}</Badge>
						{@render actionsOf(r)}
					</span>
					<span class="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
						{#if project === undefined}<span class="truncate">{r.repo}</span>{/if}
						<span class="inline-flex min-w-0 items-center gap-0.5">
							<GitBranchIcon class="size-3 shrink-0" aria-label="branch" />
							<span class="truncate font-mono">{r.w.branch ?? `${r.w.head} (detached)`}</span>
						</span>
						<span>{ago(r.t.changedAt)}</span>
						{#if r.w.size !== null}<span>{fmtBytes(r.w.size)}</span>{/if}
					</span>
					{@render chipsOf(r)}
					{#if r.sessions.length || r.gone}{@render sessionsOf(r)}{/if}
				</li>
			{/each}
		</ul>
	{/if}
	{#if visible.length && visible.length !== rows.length}
		<p class="text-xs text-muted-foreground">
			{plural(rows.length - visible.length, 'worktree')} hidden by the filter.
		</p>
	{/if}
</section>

<Dialog.Root
	open={confirming !== null}
	onOpenChange={(open) => {
		if (!open) confirming = null;
	}}
>
	<Dialog.Content>
		{#if confirming}
			{@const list = confirming.rows}
			{@const one = list.length === 1 ? list[0] : null}
			<Dialog.Header>
				<Dialog.Title>
					{#if confirming.op === 'remove'}
						{one ? `Remove the worktree “${one.t.name}”?` : `Remove ${list.length} worktrees?`}
					{:else}
						{one
							? `Take “${one.t.name}” out of the sync?`
							: `Take ${list.length} worktrees out of the sync?`}
					{/if}
				</Dialog.Title>
				<Dialog.Description>
					{#if confirming.op === 'remove'}
						Nothing is lost with {one ? 'it' : 'them'}: no uncommitted file, no commit the base
						checkout lacks. The directory and the task's branch go{list.some((r) => r.travels)
							? ', on the other machines too once nothing is lost there'
							: ''}.
					{:else}
						{one ? 'It stays' : 'They stay'} on each machine as {one ? 'it is' : 'they are'} and no longer
						{one ? 'travels' : 'travel'}. Let it travel again from its row.
					{/if}
				</Dialog.Description>
			</Dialog.Header>
			{#if !one}
				<ul class="max-h-48 overflow-y-auto text-sm">
					{#each list as r (r.t.key)}
						<li class="flex items-baseline gap-2">
							<span class="font-mono text-xs">{r.t.name}</span>
							<span class="text-xs text-muted-foreground">{r.repo}</span>
						</li>
					{/each}
				</ul>
			{/if}
			<Dialog.Footer>
				<Button variant="outline" onclick={() => (confirming = null)}>Cancel</Button>
				{#if confirming.op === 'remove'}
					<Button variant="destructive" disabled={busy} onclick={() => remove(list)}>Remove</Button>
				{:else}
					<Button disabled={busy} onclick={() => unitOp(list, 'ignore', 'taken out of the sync')}
						>Ignore</Button
					>
				{/if}
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
