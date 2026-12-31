<script lang="ts">
	// A project, or a whole workspace, with its tabs: Board, Now, Worktrees,
	// Progress, Docs, Memories, Instructions & skills, Graph. The tab lives
	// in the URL query. A workspace is no project: its header is a frame of
	// its own, as on the Projects page, and its tabs are about all of them.
	import { workspaceMenu } from '#lib/workspace-menu.js';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Grid3x3Icon from '@lucide/svelte/icons/grid-3x3';
	import LockIcon from '@lucide/svelte/icons/lock';
	import PlayIcon from '@lucide/svelte/icons/play';
	import type { Card, Doc, Issue } from '#lib/api/types.js';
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
	import InBar from '#lib/components/shell/InBar.svelte';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import Views from '#lib/components/shell/Views.svelte';
	import type { MenuItem } from '#lib/menu.js';
	import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
	import BrainIcon from '@lucide/svelte/icons/brain';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import { access } from '#lib/access.svelte.js';
	import { shell } from '#lib/shell.svelte.js';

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
		goto(`${url.pathname}${url.search}`, { replace: true, reset: false });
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

	const VIEWS = [
		{ id: 'board', label: 'Board' },
		{ id: 'now', label: 'Now' },
		{ id: 'worktrees', label: 'Worktrees' },
		{ id: 'progress', label: 'Progress' },
		{ id: 'docs', label: 'Docs' },
		{ id: 'reports', label: 'Reports' },
		{ id: 'memories', label: 'Memories' },
		{ id: 'harness', label: 'Instructions & skills' },
		{ id: 'graph', label: 'Graph' },
		{ id: 'settings', label: 'Settings' }
	];

	const menu = (): MenuItem[][] => {
		if (gone) return [];
		const why = access.why('notes:write');
		const note = (kind: 'issue' | 'memory' | 'doc', name: string, icon: MenuItem['icon']) => ({
			id: `new-${kind}`,
			label: `New ${name}…`,
			icon,
			why,
			run: () => goto(newNoteHref(ws, kind, project))
		});
		return [
			[
				note('issue', 'issue', CircleDotIcon),
				note('memory', 'memory', BrainIcon),
				note('doc', 'document', FileTextIcon)
			],
			...(project ? [] : workspaceMenu(ws).groups),
			[
				{
					id: 'grid',
					label: prefs.grid ? 'Hide the grid behind it' : 'Show a grid behind it',
					icon: Grid3x3Icon,
					why: access.why('settings:write'),
					run: () => prefs.setGrid(!prefs.grid)
				}
			]
		];
	};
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
		{#snippet lock()}
			{#if project && privacy.isPrivate(ws, project)}
				<LockIcon class="size-3.5 shrink-0 text-muted-foreground" aria-label="Private" />
			{/if}
		{/snippet}
		<PageHead
			title={project ?? live.wsName(ws)}
			crumbs={[
				{ label: 'Projects', href: '/projects' },
				...(project ? [{ label: live.wsName(ws), href: projectHref(ws) }] : [])
			]}
			figure={missing || gone
				? undefined
				: [...(project ? [] : [plural(listed.length, 'project')]), ...facts].join(' · ')}
			mark={lock}
			actions={menu}
			scoped={false}
		/>
		{#if !missing && !gone}
			<InBar place="views">
				<Views label="About it" views={VIEWS} now={tab} onpick={setTab} many />
			</InBar>
		{/if}
		{#if !gone}
			<InBar place="main">
				<Button
					size="sm"
					class={shell.phone ? 'self-end' : 'h-8'}
					disabled={!live.hosts.some((h) => h.connected) || missing}
					needs="sessions:launch"
					title={live.hosts.some((h) => h.connected)
						? 'Start a Claude Code session here'
						: 'No host is connected'}
					onclick={() => starter.show({ ws, project })}
				>
					<PlayIcon /> Start
				</Button>
			</InBar>
		{/if}
		{#if gone}
			<NotAWorkspace {ws} />
		{:else if projects.error}
			<p class="text-sm text-critical" role="alert">{projects.error}</p>
		{/if}
		{#if missing && project}
			<NotAProject {ws} name={project} {stone} />
		{/if}
		<div
			class={missing || gone ? 'hidden' : 'flex flex-col gap-3 text-sm'}
			role="tabpanel"
			aria-label={VIEWS.find((v) => v.id === tab)?.label}
		>
			{#if !data && !projects.error}
				<p class="text-sm text-muted-foreground">Loading…</p>
			{:else if data}
				<!-- only the shown tab does its work (fetches, the force layout) -->

				{#if tab === 'board'}<BoardTab {ws} {issues} {closed} showProject={project === null} />{/if}

				{#if tab === 'now'}<NowTab {ws} {project} />{/if}

				{#if tab === 'worktrees'}<WorktreeTable ws={[ws]} project={project ?? undefined} />{/if}

				{#if tab === 'progress'}<ProgressTab {ws} {project} />{/if}

				{#if tab === 'docs'}<DocsTab {ws} {docs} showProject={project === null} />{/if}

				{#if tab === 'reports'}<ReportsTab {ws} {project} />{/if}

				{#if tab === 'memories'}<MemoriesTab {ws} {memories} showProject={project === null} />{/if}

				{#if tab === 'harness'}<HarnessTab {ws} {project} />{/if}

				{#if tab === 'graph'}<GraphTab {ws} {project} />{/if}
				{#if tab === 'settings'}<SettingsTab {ws} {project} />{/if}
			{/if}
		</div>
	</div>
</div>
