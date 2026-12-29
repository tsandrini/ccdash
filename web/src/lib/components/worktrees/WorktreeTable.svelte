<script lang="ts">
	// Worktrees as tasks, in the panel's table: one row per worktree with
	// its copies on the machines as chips, what it holds, the sessions
	// around it, its last change and size. Searched (the words marked),
	// filtered by repository and state, sorted by its columns and paged;
	// picked rows are removed or taken out of the sync together. By its own
	// width it sheds columns (a portrait screen: the repository, the
	// sessions and the size move under their neighbours) and becomes cards
	// (a phone). Narrowed to a workspace, a project or a machine by the
	// caller, which may also keep the view (bound) in its address.
	import type { ColumnDef } from '@tanstack/table-core';
	import ClipboardIcon from '@lucide/svelte/icons/clipboard';
	import FlaskConicalIcon from '@lucide/svelte/icons/flask-conical';
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import GitBranchIcon from '@lucide/svelte/icons/git-branch';
	import GitMergeIcon from '@lucide/svelte/icons/git-merge';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import RefreshCwOffIcon from '@lucide/svelte/icons/refresh-cw-off';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import Undo2Icon from '@lucide/svelte/icons/undo-2';
	import { goto } from '$app/navigation';
	import type { Session } from '#lib/api/types.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { putBackWorktree, removeWorktree, tryWorktree, workspaceUnitOp } from '#lib/api/index.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import DataTable from '#lib/components/data-table/DataTable.svelte';
	import { PAGE_SIZES } from '#lib/components/data-table/Pager.svelte';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { renderSnippet } from '#lib/components/ui/data-table/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { fmtBytes, fmtDuration, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { searchWords } from '#lib/match.js';
	import { label, shown } from '#lib/session.js';
	import { cn, copyText } from '#lib/utils.js';
	import { useSyncView, useWorktrees } from '#lib/worktrees.svelte.js';
	import {
		holdsWork,
		landing,
		repoOf,
		tryable,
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
		type Standing,
		type TaskFacts
	} from '#lib/worktrees.js';
	import { runOn } from '#lib/run.svelte.js';
	import { access } from '#lib/access.svelte.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import type { Menu, MenuItem } from '#lib/menu.js';
	import { copyLink, copyPath, newTab } from '#lib/menu-links.js';
	import { sessionMenu } from '#lib/session-menu.js';
	import { told } from '#lib/told.svelte.js';
	import WorktreeFilters from './WorktreeFilters.svelte';

	/** The table's own width from which every column has room. */
	const WIDE = 1040;
	/** Below it the rows are cards. */
	const CARDS = 640;

	let {
		ws = null,
		project = undefined,
		host = null,
		search = $bindable(''),
		sort = $bindable('-changed'),
		page = $bindable(1),
		size = $bindable(PAGE_SIZES[0]),
		hidden = $bindable([]),
		repos = $bindable([]),
		states = $bindable([])
	}: {
		/** Only these workspaces'; null or empty for all. */
		ws?: string[] | null;
		/** Only this project's; null is the workspace root's own repository,
		 * undefined every project. */
		project?: string | null;
		/** Only those with a copy on this machine, read as that copy. */
		host?: string | null;
		search?: string;
		/** The sorting, as the table's `encodeSort` writes it. */
		sort?: string;
		page?: number;
		size?: number;
		/** The columns the reader hid. */
		hidden?: string[];
		/** The chosen repositories (`<workspace>/<project>`); none is any. */
		repos?: string[];
		/** The chosen states (`TaskState`); none is any. */
		states?: string[];
	} = $props();

	const store = useWorktrees();
	const sync = useSyncView();

	let width = $state(0);
	let picked = $state<string[]>([]);
	let busy = $state(false);
	let confirming = $state<{ rows: Row[]; op: 'remove' | 'ignore' } | null>(null);

	type Row = TaskFacts & {
		key: string;
		/** The copy the figures are of: the picked machine's, else the lead. */
		w: Copy;
		stand: Standing;
		chips: MachineChip[];
		sessions: Session[];
		/** Sessions around it that the panel no longer lists. */
		gone: number;
		/** The copy a removal is asked of: one that can go, on a machine that is on. */
		goes: Copy | null;
		travels: boolean;
		removed: boolean;
	};

	const all = $derived.by((): Row[] => {
		const view = sync.view;
		return tasksOf(store.copies)
			.filter((t) => !ws?.length || ws.includes(t.workspace))
			.filter((t) => project === undefined || (t.project ?? null) === project)
			.filter((t) => !host || t.copies.some((c) => c.host === host))
			.map((t): Row => {
				const w = (host && t.copies.find((c) => c.host === host)) || t.lead;
				const unit = (t.unit && view?.units.find((u) => u.unit === t.unit)) || null;
				const removal = (t.unit && view?.removed[t.unit]) || null;
				const known = t.sessions.map((id) => live.sessions.get(id));
				const sessions = known.filter((s): s is Session => !!s && s.activity !== 'gone');
				return {
					t,
					key: t.key,
					repo: repoKey(t),
					states: taskStates(t, sessions.length > 0),
					w,
					stand: standing(w),
					chips: machineChips(t, unit, removal),
					sessions,
					gone: known.length - sessions.length,
					goes:
						!holdsWork(t) || removable(w)
							? ([w, ...t.copies].find((c) => removable(c) && live.connected(c.host)) ?? null)
							: null,
					travels: t.copies.some((c) => c.sync?.travels && !c.sync.removed_on),
					removed: Boolean(removal) || t.kept
				};
			});
	});
	const rows = $derived(all.filter((r) => passesFilters(r, repos, states)));
	const words = $derived(searchWords(search));

	/** What the search looks through for a row. */
	const textOf = (r: Row) =>
		[
			r.t.name,
			r.repo,
			r.w.branch ?? r.w.head,
			...r.chips.flatMap((c) => [c.host, c.label]),
			...r.sessions.map(label)
		].join(' ');

	const tier = $derived(width >= WIDE ? 'wide' : width >= CARDS ? 'middle' : 'cards');
	// NOTE: on a middle width these three show under their neighbours, not as columns
	const folded = $derived(tier === 'middle' ? ['repo', 'sessions', 'size'] : []);
	const everyRepo = $derived(project === undefined);

	const columns = $derived.by((): ColumnDef<Row>[] => [
		{
			id: 'name',
			accessorFn: (r) => r.t.name,
			header: 'Worktree',
			cell: ({ row }) => renderSnippet(nameCell, row.original),
			enableHiding: false,
			meta: { label: 'Worktree', cellClass: 'max-w-72' }
		},
		...(everyRepo
			? [
					{
						id: 'repo',
						accessorFn: (r) => r.repo,
						header: 'Repository',
						cell: ({ row }) => renderSnippet(repoCell, row.original),
						enableHiding: tier === 'wide',
						meta: { label: 'Repository' }
					} satisfies ColumnDef<Row>
				]
			: []),
		{
			id: 'holds',
			accessorFn: (r) => r.w.changed + r.w.untracked + (r.w.ahead ?? 0),
			header: 'Holds',
			cell: ({ row }) => renderSnippet(holdsCell, row.original),
			sortDescFirst: true,
			meta: { label: 'Holds', title: 'Changed and new files, commits to land' }
		},
		{
			id: 'sessions',
			accessorFn: (r) => r.sessions.length,
			header: 'Sessions',
			cell: ({ row }) => renderSnippet(sessionsCell, row.original),
			sortDescFirst: true,
			enableHiding: tier === 'wide',
			meta: { label: 'Sessions', cellClass: 'max-w-56' }
		},
		{
			id: 'machines',
			header: 'Machines',
			cell: ({ row }) => renderSnippet(chipsCell, row.original),
			enableSorting: false,
			meta: { label: 'Machines' }
		},
		{
			id: 'changed',
			accessorFn: (r) => r.t.changedAt,
			header: 'Last change',
			cell: ({ row }) => renderSnippet(changedCell, row.original),
			sortDescFirst: true,
			meta: { label: 'Last change', headClass: 'text-right', cellClass: 'text-right' }
		},
		{
			id: 'size',
			accessorFn: (r) => r.w.size ?? -1,
			header: 'Size',
			cell: ({ row }) => renderSnippet(sizeCell, row.original),
			sortDescFirst: true,
			enableHiding: tier === 'wide',
			meta: {
				label: 'Size',
				title: 'Bytes on disk, dependencies and build output included',
				headClass: 'text-right',
				cellClass: 'text-right'
			}
		},
		{
			id: '_actions',
			header: () => renderSnippet(noHeader),
			cell: ({ row }) => renderSnippet(actionsCell, row.original),
			enableSorting: false,
			enableHiding: false,
			meta: { headClass: 'w-9', cellClass: 'w-9' }
		}
	]);

	const failed = (e: unknown) => {
		if (e instanceof Unauthorized) live.needToken = true;
		return e instanceof Error ? e.message : String(e);
	};

	/** Runs one call per row; says what went and what was refused. */
	async function each(list: Row[], done: string, call: (r: Row) => Promise<unknown>) {
		busy = true;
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
		picked = [];
		const went = ok ? `${plural(ok, 'worktree')} ${done}. ` : '';
		told.say(went + refused.join(' · '), refused.length > 0);
		store.load();
	}

	const remove = (list: Row[]) =>
		each(list, 'removed', (r) => removeWorktree(r.goes!.host, r.goes!.path));
	const unitOp = (list: Row[], op: 'include' | 'ignore', done: string) =>
		each(list, done, (r) => workspaceUnitOp(r.t.unit!, { op, host: null, value: null }));

	/** The copy a worktree is landed from: the row's own where a machine
	 * is picked or a session works in it, else the one on the machine
	 * this device sits on, where it has one. */
	function landCopy(r: Row): Copy {
		if (host || r.w.sessions.length) return r.w;
		return r.t.copies.find((c) => c.host === live.here && !c.missing) ?? r.w;
	}

	/** Whether a shell can be had on the machine a worktree is landed on. */
	const landable = (r: Row) => {
		const on = landCopy(r).host;
		return live.connected(on) && live.features(on).terminal;
	};

	/** A shell on that machine, in the repository, with the commands that
	 * land the worktree waiting to be placed one at a time. */
	function land(r: Row) {
		const copy = landCopy(r);
		runOn({
			host: copy.host,
			cwd: repoOf(copy) ?? copy.path,
			commands: landing(copy),
			title: `land ${r.t.name}`
		});
	}

	/** Try it here, or put it back: asked of the copy a landing would use. */
	async function tryout(r: Row, what: 'try' | 'back') {
		const copy = what === 'back' ? (r.t.copies.find((c) => c.tried) ?? r.w) : landCopy(r);
		busy = true;
		try {
			const call = what === 'try' ? tryWorktree : putBackWorktree;
			told.say((await call(copy.host, copy.path)).message);
		} catch (e) {
			told.say(`${r.t.name}: ${failed(e)}`, true);
		} finally {
			busy = false;
		}
		store.load();
	}

	async function copyLanding(r: Row) {
		const ok = await copyText(landing(r.w).join('\n'));
		told.say(
			ok
				? `The commands that land ${r.t.name} are on the clipboard.`
				: 'The browser refused the clipboard.',
			!ok
		);
	}

	/** What can be done with a worktree: behind its "…" and on a right click. */
	function menuOf(r: Row): Menu {
		const href = worktreeHref(r.w);
		const commands = landing(r.w);
		const waits = busy ? 'Something else is still being done.' : undefined;
		const manage = access.why('worktrees:manage') ?? waits;
		const sync = access.why('workspace:manage') ?? waits;
		const from = landCopy(r);
		const here: MenuItem[] = [
			{ id: 'open', label: 'Open', icon: FolderGitIcon, run: () => goto(href) },
			newTab(href)
		];
		if (r.sessions.length)
			here.push({
				id: 'session',
				label: 'Open its session',
				icon: MessageSquareIcon,
				run: () => goto(`/sessions/${r.sessions[0].id}`)
			});
		const ways: MenuItem[] = [];
		if (r.t.copies.some((c) => c.tried))
			ways.push({
				id: 'put-back',
				label: 'Put it back',
				about: "Its files leave the repository's own checkout again",
				icon: Undo2Icon,
				why: manage,
				run: () => tryout(r, 'back')
			});
		else if (tryable(from) && live.connected(from.host))
			ways.push({
				id: 'try',
				label: 'Try it here',
				about: `Its changes in the repository's own checkout on ${from.host}, following it`,
				icon: FlaskConicalIcon,
				why: manage,
				run: () => tryout(r, 'try')
			});
		if (commands.length && landable(r))
			ways.push({
				id: 'land',
				label: 'Land it…',
				about: `A shell on ${from.host} with its commands, each for you to send`,
				icon: GitMergeIcon,
				why: access.why('shells:use'),
				run: () => land(r)
			});
		if (commands.length)
			ways.push({
				id: 'copy-landing',
				label: 'Copy the commands that land it',
				about: 'For your terminal: ccdash commits nothing',
				icon: ClipboardIcon,
				run: () => copyLanding(r)
			});
		const travel: MenuItem[] = [];
		if (r.t.unit && r.removed)
			travel.push({
				id: 'bring-back',
				label: 'Bring it back',
				about: 'The copies that are left travel again',
				icon: RefreshCwIcon,
				why: sync,
				run: () => unitOp([r], 'include', 'brought back')
			});
		else if (r.t.unit && r.travels)
			travel.push({
				id: 'ignore',
				label: 'Ignore for the sync…',
				icon: RefreshCwOffIcon,
				why: access.why('workspace:manage'),
				run: () => (confirming = { rows: [r], op: 'ignore' })
			});
		else if (r.t.unit && live.hub?.features.worktree_sync)
			travel.push({
				id: 'include',
				label: 'Let it travel',
				icon: RefreshCwIcon,
				why: sync,
				run: () => unitOp([r], 'include', 'set to travel')
			});
		const held = holdsWork(r.t)
			? 'It holds work: land it or undo it first'
			: 'Its machine is offline';
		return {
			label: r.t.name,
			href,
			groups: [
				here,
				ways,
				travel,
				[copyLink(href), copyPath(r.w.path)],
				[
					{
						id: 'remove',
						label: 'Remove…',
						icon: Trash2Icon,
						destructive: true,
						why: access.why('worktrees:manage') ?? (r.goes ? null : held),
						run: () => (confirming = { rows: [r], op: 'remove' })
					}
				]
			]
		};
	}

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

{#snippet noHeader()}<span class="sr-only">Actions</span>{/snippet}

{#snippet branch(r: Row)}
	<span class="flex min-w-0 items-center gap-1 text-xs text-muted-foreground">
		<GitBranchIcon class="size-3 shrink-0" aria-label="branch" />
		<span class="truncate font-mono"
			><Highlight text={r.w.branch ?? `${r.w.head} (detached)`} {words} /></span
		>
		{#if r.w.behind}<span class="shrink-0">· {r.w.behind} behind</span>{/if}
	</span>
{/snippet}

{#snippet repoLink(r: Row)}
	<a
		class="truncate text-xs hover:underline"
		href="/projects/{encodeURIComponent(r.t.workspace)}{r.t.project
			? `/${encodeURIComponent(r.t.project)}`
			: ''}?tab=worktrees"
	>
		<span class="text-muted-foreground"><Highlight text="{r.t.workspace}/" {words} /></span
		><Highlight text={r.t.project ?? '.'} {words} />
	</a>
{/snippet}

{#snippet nameCell(r: Row)}
	<div class="flex min-w-0 flex-col">
		<a
			href={worktreeHref(r.w)}
			class="flex min-w-0 items-center gap-1.5 font-medium hover:underline"
			title={r.w.path}
		>
			<FolderGitIcon class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
			<span class="truncate"><Highlight text={r.t.name} {words} /></span>
		</a>
		{@render branch(r)}
		{#if tier === 'middle' && everyRepo}{@render repoLink(r)}{/if}
	</div>
{/snippet}

{#snippet repoCell(r: Row)}{@render repoLink(r)}{/snippet}

{#snippet sessionsOf(r: Row)}
	{#if r.sessions.length || r.gone}
		<div class="flex min-w-0 flex-col gap-0.5">
			{#each r.sessions.slice(0, 3) as s (s.id)}
				<a
					class="inline-flex min-w-0 items-center gap-1 text-xs hover:underline"
					href="/sessions/{s.id}"
					title="{label(s)} · {shown(s).replace('_', ' ')}"
					{@attach contextMenu(() => sessionMenu(s))}
				>
					<i class="inline-block size-1.5 shrink-0 rounded-full {DOT[shown(s)]}" aria-hidden="true"
					></i>
					<span class="truncate"><Highlight text={label(s)} {words} /></span>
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
	{/if}
{/snippet}

{#snippet sessionsCell(r: Row)}
	{#if r.sessions.length || r.gone}{@render sessionsOf(r)}{:else}
		<span class="text-xs text-muted-foreground">—</span>
	{/if}
{/snippet}

{#snippet holdsCell(r: Row)}
	<div class="flex min-w-0 flex-col items-start gap-1">
		<Badge variant={r.stand.tone} class="whitespace-nowrap">{r.stand.text}</Badge>
		{@render triedMark(r)}
		{#if tier === 'middle'}{@render sessionsOf(r)}{/if}
	</div>
{/snippet}

{#snippet chipsCell(r: Row)}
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
				<span class="truncate"><Highlight text={c.host} {words} /></span>
				<span class="truncate text-foreground/80"><Highlight text={c.label} {words} /></span>
			</svelte:element>
		{/each}
	</div>
{/snippet}

{#snippet changedCell(r: Row)}
	<div class="flex flex-col text-xs whitespace-nowrap text-muted-foreground tabular-nums">
		<span>{ago(r.t.changedAt)}</span>
		{#if tier === 'middle' && r.w.size !== null}<span>{fmtBytes(r.w.size)}</span>{/if}
	</div>
{/snippet}

{#snippet sizeCell(r: Row)}
	<span class="text-xs whitespace-nowrap text-muted-foreground tabular-nums"
		>{r.w.size !== null ? fmtBytes(r.w.size) : '—'}</span
	>
{/snippet}

{#snippet triedMark(r: Row)}
	{@const on = r.t.copies.find((c) => c.tried)}
	{#if on}
		<Badge
			variant="outline"
			class="shrink-0 whitespace-nowrap"
			title="Its changes are in the repository's own checkout on {on.host} now, and follow it"
			data-testid="worktree-tried">tried on {on.host}</Badge
		>
	{/if}
{/snippet}

{#snippet actionsCell(r: Row)}
	<MoreButton label="Actions for {r.t.name}" menu={() => menuOf(r)} />
{/snippet}

{#snippet card(r: Row)}
	<div class="flex min-w-0 flex-col gap-1.5" data-testid="worktree-card-row">
		<span class="flex min-w-0 items-center gap-2">
			<a class="truncate font-medium hover:underline" href={worktreeHref(r.w)}
				><Highlight text={r.t.name} {words} /></a
			>
			<Badge variant={r.stand.tone} class="ml-auto shrink-0">{r.stand.text}</Badge>
			{@render triedMark(r)}
			{@render actionsCell(r)}
		</span>
		<span class="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
			{#if everyRepo}{@render repoLink(r)}{/if}
			{@render branch(r)}
			<span>{ago(r.t.changedAt)}</span>
			{#if r.w.size !== null}<span>{fmtBytes(r.w.size)}</span>{/if}
		</span>
		{@render chipsCell(r)}
		{@render sessionsOf(r)}
	</div>
{/snippet}

{#snippet filters()}
	<WorktreeFilters
		facts={all}
		bind:repos
		bind:states
		withRepos={everyRepo}
		onchange={() => (page = 1)}
	/>
{/snippet}

{#snippet bulk(ticked: Row[])}
	{@const canGo = ticked.filter((r) => r.goes)}
	{@const canIgnore = ticked.filter((r) => r.t.unit && r.travels)}
	<Button
		variant="outline"
		size="xs"
		disabled={busy || !canGo.length}
		needs="worktrees:manage"
		onclick={() => (confirming = { rows: canGo, op: 'remove' })}
	>
		Remove {canGo.length === ticked.length ? '' : `the ${canGo.length} that can go`}…
	</Button>
	{#if canIgnore.length}
		<Button
			variant="outline"
			size="xs"
			disabled={busy}
			needs="workspace:manage"
			onclick={() => (confirming = { rows: canIgnore, op: 'ignore' })}
		>
			Ignore {canIgnore.length === ticked.length ? '' : canIgnore.length} for the sync…
		</Button>
	{/if}
	{#if canGo.length < ticked.length}
		<span class="text-xs text-muted-foreground">
			{ticked.length - canGo.length} cannot go: work to land, or a machine that is offline.
		</span>
	{/if}
{/snippet}

<section class="flex min-w-0 flex-col gap-2" data-testid="worktree-table" data-tier={tier}>
	{#if store.failed && store.hosts === null}
		<p class="text-sm text-destructive" role="alert">The worktrees could not be loaded.</p>
	{/if}
	<DataTable
		name="worktrees"
		{columns}
		{rows}
		rowId={(r) => r.key}
		text={textOf}
		bind:search
		bind:sort
		bind:page
		bind:size
		bind:hidden={
			() => [...new Set([...hidden, ...folded])],
			(ids) => (hidden = ids.filter((id) => !folded.includes(id)))
		}
		bind:selected={picked}
		bind:width
		loading={store.hosts === null && !store.failed}
		selectable
		label="Worktrees"
		noun="worktree"
		searchHint="Search names, branches, machines"
		emptyText={all.length
			? 'No worktree passes the filters.'
			: 'No worktree here. A session makes one with the worktree tools or ccdash worktree new.'}
		menu={menuOf}
		{filters}
		{bulk}
		{card}
		cardBelow={CARDS}
	/>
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
					{#each list as r (r.key)}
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
					<Button
						variant="destructive"
						disabled={busy}
						needs="worktrees:manage"
						onclick={() => remove(list)}>Remove</Button
					>
				{:else}
					<Button
						disabled={busy}
						needs="workspace:manage"
						onclick={() => unitOp(list, 'ignore', 'taken out of the sync')}>Ignore</Button
					>
				{/if}
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
