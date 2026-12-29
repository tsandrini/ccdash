<script lang="ts">
	// A project, or a whole workspace, with its tabs: Board, Now, Worktrees,
	// Progress, Docs, Memories, Instructions & skills, Graph. The tab lives
	// in the URL query. A workspace is no project: its header is a frame of
	// its own, as on the Projects page, and its tabs are about all of them.
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { workspaceMenu } from '#lib/workspace-menu.js';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import FoldersIcon from '@lucide/svelte/icons/folders';
	import Grid3x3Icon from '@lucide/svelte/icons/grid-3x3';
	import LockIcon from '@lucide/svelte/icons/lock';
	import PlayIcon from '@lucide/svelte/icons/play';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import type { Card, Doc, Issue } from '#lib/api/types.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import * as Tabs from '#lib/components/ui/tabs/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { newNoteHref, PRIORITY_RANK, projectHref } from '#lib/notes.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import { standingOf } from '#lib/project-registry.js';
	import { projects } from '#lib/projects.svelte.js';
	import { starter } from '#lib/starter.svelte.js';
	import BoardTab from './BoardTab.svelte';
	import DocsTab from './DocsTab.svelte';
	import GraphTab from './GraphTab.svelte';
	import HarnessTab from './HarnessTab.svelte';
	import MemoriesTab from './MemoriesTab.svelte';
	import NotAProject from './NotAProject.svelte';
	import NotAWorkspace from '#lib/components/workspaces/NotAWorkspace.svelte';
	import NowTab from './NowTab.svelte';
	import ProgressTab from './ProgressTab.svelte';
	import ReportsTab from './ReportsTab.svelte';
	import SettingsTab from './SettingsTab.svelte';
	import WorktreeTable from '#lib/components/worktrees/WorktreeTable.svelte';
	import { privacy } from '#lib/private.svelte.js';

	const TABS = [
		'board',
		'now',
		'worktrees',
		'progress',
		'docs',
		'reports',
		'memories',
		'harness',
		'graph',
		'settings'
	] as const;

	let { ws, project }: { ws: string; project: string | null } = $props();

	const tab = $derived(TABS.find((t) => t === page.url.searchParams.get('tab')) ?? 'board');

	function setTab(value: string) {
		const url = new URL(page.url.href);
		if (value === 'board') url.searchParams.delete('tab');
		else url.searchParams.set('tab', value);
		goto(`${url.pathname}${url.search}`, { replace: true });
	}

	$effect(() => {
		void live.notes.n;
		void projects.claimsSignature;
		void live.workspaces;
		if (live.ready && live.workspaces.includes(ws)) projects.schedule(ws);
	});

	const data = $derived(projects.workspace(ws));
	/** The page was asked for a name that is no project (a directory, a removed one). */
	const missing = $derived(
		project !== null &&
			data !== undefined &&
			standingOf(
				project,
				data.projects.map((p) => p.project),
				data.removed
			) !== 'listed'
	);
	/** The hub has no such workspace: archived, deleted, or never one. */
	const gone = $derived(live.ready && !live.workspaces.includes(ws));
	const stone = $derived(data?.removed.find((r) => r.name === project) ?? null);
	/** The workspace's projects; its own notes are none. */
	const listed = $derived((data?.projects ?? []).filter((p) => p.project !== null));
	const parts = $derived(
		(data?.projects ?? []).filter((p) => project === null || p.project === project)
	);
	const issues = $derived(
		parts
			.flatMap((p) => p.issues)
			.sort(
				(a: Issue, b: Issue) =>
					PRIORITY_RANK[a.priority] - PRIORITY_RANK[b.priority] || b.updated_at - a.updated_at
			)
	);
	const closed = $derived(
		parts.flatMap((p) => p.closed).sort((a, b) => (b.closed_at ?? 0) - (a.closed_at ?? 0))
	);
	const docs = $derived(
		parts
			.flatMap((p) => p.docs)
			.sort((a: Doc, b: Doc) => Number(b.hot) - Number(a.hot) || b.updated_at - a.updated_at)
	);
	const reports = $derived(
		parts
			.flatMap((p) => p.reports)
			.sort((a: Doc, b: Doc) => Number(b.hot) - Number(a.hot) || b.updated_at - a.updated_at)
	);
	const memories = $derived(
		parts
			.flatMap((p) => p.memories)
			.sort(
				(a: Card, b: Card) =>
					Number(a.status !== 'active') - Number(b.status !== 'active') ||
					b.recalls - a.recalls ||
					b.updated_at - a.updated_at
			)
	);
	const inProgress = $derived(issues.filter((i) => i.in_progress).length);
	const facts = $derived(
		[
			plural(issues.length, 'open issue'),
			inProgress ? `${inProgress} in progress` : null,
			plural(memories.length, 'memory', 'memories'),
			plural(docs.length, 'doc'),
			reports.length ? plural(reports.length, 'report') : null
		].filter(Boolean)
	);
</script>

<svelte:head>
	<title>{project ?? ws} · Projects · ccdash</title>
</svelte:head>

<div class="min-h-full" class:board-grid={prefs.grid}>
	<div
		class="mx-auto flex {tab === 'graph'
			? 'max-w-[120rem]'
			: 'max-w-6xl'} flex-col gap-3 p-3 sm:p-4"
	>
		{#if project}
			<header class="flex flex-wrap items-center gap-2">
				<nav class="flex min-w-0 items-baseline gap-1.5 text-sm" aria-label="Breadcrumb">
					<a class="text-muted-foreground hover:underline" href="/projects">Projects</a>
					<span class="text-muted-foreground">/</span>
					<a class="text-muted-foreground hover:underline" href={projectHref(ws)}
						>{live.wsName(ws)}</a
					>
					<span class="text-muted-foreground">/</span>
					<h2 class="truncate text-base font-semibold">{project}</h2>
					{#if privacy.isPrivate(ws, project)}
						<LockIcon
							class="size-3.5 shrink-0 self-center text-muted-foreground"
							aria-label="Private"
						/>
					{/if}
				</nav>
				{#if !missing && !gone}<span class="text-xs text-muted-foreground">{facts.join(' · ')}</span
					>{/if}
				{@render actions()}
			</header>
		{:else}
			<header
				class="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-xl border bg-muted/50 px-3 py-2.5"
				data-testid="workspace-header"
				{@attach contextMenu(() => (gone ? null : workspaceMenu(ws)))}
			>
				<span
					class="flex size-10 shrink-0 items-center justify-center rounded-lg border bg-card text-muted-foreground"
					aria-hidden="true"><FoldersIcon class="size-5" /></span
				>
				<div class="flex min-w-0 flex-1 basis-64 flex-col">
					<nav
						class="flex items-baseline gap-1.5 text-xs text-muted-foreground"
						aria-label="Breadcrumb"
					>
						<a class="hover:underline" href="/projects">Projects</a>
						<span>/</span>
						<span>Workspace</span>
					</nav>
					<div class="flex min-w-0 flex-wrap items-baseline gap-x-2">
						<h2 class="truncate text-lg leading-tight font-semibold">{live.wsName(ws)}</h2>
						{#if live.wsName(ws) !== ws}
							<span class="font-mono text-xs text-muted-foreground">{ws}</span>
						{/if}
					</div>
					{#if !gone}
						<span class="text-xs text-muted-foreground"
							>{[plural(listed.length, 'project'), ...facts].join(' · ')}</span
						>
					{/if}
				</div>
				<div class="flex w-full items-center gap-2 sm:w-auto">
					{@render actions()}
					{#if !gone}<MoreButton
							label="More for {live.wsName(ws)}"
							menu={() => workspaceMenu(ws)}
						/>{/if}
				</div>
			</header>
		{/if}
		{#if gone}
			<NotAWorkspace {ws} />
		{:else if projects.error}
			<p class="text-sm text-critical" role="alert">{projects.error}</p>
		{/if}
		{#if missing && project}
			<NotAProject {ws} name={project} {stone} />
		{/if}
		<Tabs.Root value={tab} onValueChange={setTab} class={missing || gone ? 'hidden' : 'gap-3'}>
			<div>
				<Tabs.List
					class="w-fit flex-wrap justify-start group-data-[orientation=horizontal]/tabs:h-auto"
				>
					<Tabs.Trigger value="board">Board</Tabs.Trigger>
					<Tabs.Trigger value="now">Now</Tabs.Trigger>
					<Tabs.Trigger value="worktrees">Worktrees</Tabs.Trigger>
					<Tabs.Trigger value="progress">Progress</Tabs.Trigger>
					<Tabs.Trigger value="docs">Docs</Tabs.Trigger>
					<Tabs.Trigger value="reports">Reports</Tabs.Trigger>
					<Tabs.Trigger value="memories">Memories</Tabs.Trigger>
					<Tabs.Trigger value="harness">Instructions &amp; skills</Tabs.Trigger>
					<Tabs.Trigger value="graph">Graph</Tabs.Trigger>
					<Tabs.Trigger value="settings">Settings</Tabs.Trigger>
				</Tabs.List>
			</div>
			{#if !data && !projects.error}
				<p class="text-sm text-muted-foreground">Loading…</p>
			{:else if data}
				<!-- only the shown tab does its work (fetches, the force layout) -->
				<Tabs.Content value="board">
					{#if tab === 'board'}<BoardTab
							{ws}
							{issues}
							{closed}
							showProject={project === null}
						/>{/if}
				</Tabs.Content>
				<Tabs.Content value="now"
					>{#if tab === 'now'}<NowTab {ws} {project} />{/if}</Tabs.Content
				>
				<Tabs.Content value="worktrees">
					{#if tab === 'worktrees'}<WorktreeTable ws={[ws]} project={project ?? undefined} />{/if}
				</Tabs.Content>
				<Tabs.Content value="progress">
					{#if tab === 'progress'}<ProgressTab {ws} {project} />{/if}
				</Tabs.Content>
				<Tabs.Content value="docs">
					{#if tab === 'docs'}<DocsTab {ws} {docs} showProject={project === null} />{/if}
				</Tabs.Content>
				<Tabs.Content value="reports">
					{#if tab === 'reports'}<ReportsTab {ws} {project} />{/if}
				</Tabs.Content>
				<Tabs.Content value="memories">
					{#if tab === 'memories'}<MemoriesTab
							{ws}
							{memories}
							showProject={project === null}
						/>{/if}
				</Tabs.Content>
				<Tabs.Content value="harness">
					{#if tab === 'harness'}<HarnessTab {ws} {project} />{/if}
				</Tabs.Content>
				<Tabs.Content value="graph"
					>{#if tab === 'graph'}<GraphTab {ws} {project} />{/if}</Tabs.Content
				>
				<Tabs.Content value="settings"
					>{#if tab === 'settings'}<SettingsTab {ws} {project} />{/if}</Tabs.Content
				>
			{/if}
		</Tabs.Root>
	</div>
</div>

{#snippet actions()}
	{#if !gone}
		<Button
			size="sm"
			class="ml-auto"
			disabled={!live.hosts.some((h) => h.connected) || missing}
			needs="sessions:launch"
			title={live.hosts.some((h) => h.connected)
				? 'Start a Claude Code session here'
				: 'No host is connected'}
			onclick={() => starter.show({ ws, project })}
		>
			<PlayIcon /> Start
		</Button>
		<DropdownMenu.Root>
			<DropdownMenu.Trigger>
				{#snippet child({ props })}
					<Button variant="outline" size="sm" needs="notes:write" {...props}>
						<PlusIcon /> New <ChevronDownIcon class="size-3 opacity-60" />
					</Button>
				{/snippet}
			</DropdownMenu.Trigger>
			<DropdownMenu.Content align="end">
				<DropdownMenu.Item>
					{#snippet child({ props })}
						<a href={newNoteHref(ws, 'issue', project)} {...props}>Issue</a>
					{/snippet}
				</DropdownMenu.Item>
				<DropdownMenu.Item>
					{#snippet child({ props })}
						<a href={newNoteHref(ws, 'memory', project)} {...props}>Memory</a>
					{/snippet}
				</DropdownMenu.Item>
				<DropdownMenu.Item>
					{#snippet child({ props })}
						<a href={newNoteHref(ws, 'doc', project)} {...props}>Document</a>
					{/snippet}
				</DropdownMenu.Item>
			</DropdownMenu.Content>
		</DropdownMenu.Root>
		<Button
			variant={prefs.grid ? 'secondary' : 'ghost'}
			size="icon"
			aria-label="Grid behind the board"
			aria-pressed={prefs.grid}
			title="Grid"
			needs="settings:write"
			onclick={() => prefs.setGrid(!prefs.grid)}
		>
			<Grid3x3Icon />
		</Button>
	{/if}
{/snippet}
