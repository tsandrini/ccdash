<script lang="ts">
	// The Projects overview: the projects sessions ask for, then per
	// workspace in scope the flagged notes, a card per project (one without
	// notes too) and the removed projects, each to be restored; a search box
	// over every note with kind, sort and retired-notes toggles. Results can
	// be picked across searches and exported as an archive for someone
	// without ccdash.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { Unauthorized } from '#lib/api/client.js';
	import { exportNotes, type Hit } from '#lib/api/index.js';
	import type { Ask, ProjectRequest, Tombstone } from '#lib/api/types.js';
	import Pager, { PAGE_SIZES } from '#lib/components/data-table/Pager.svelte';
	import AskCard from '#lib/components/app/AskCard.svelte';
	import LockIcon from '@lucide/svelte/icons/lock';
	import NoteRow from '#lib/components/notes/NoteRow.svelte';
	import SearchFilters from '#lib/components/notes/SearchFilters.svelte';
	import NewProjectDialog from '#lib/components/projects/NewProjectDialog.svelte';
	import ProjectCard from '#lib/components/projects/ProjectCard.svelte';
	import RestoreProjectDialog from '#lib/components/projects/RestoreProjectDialog.svelte';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { plural } from '#lib/format.js';
	import { MAX_Q } from '#lib/list.js';
	import { live } from '#lib/live/store.svelte.js';
	import { needs } from '#lib/access.svelte.js';
	import { newNoteHref, projectHref } from '#lib/notes.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { privacy } from '#lib/private.svelte.js';
	import { removalText } from '#lib/project-registry.js';
	import { label } from '#lib/session.js';
	import { NoteSearch } from '#lib/notesearch.svelte.js';
	import { projects } from '#lib/projects.svelte.js';
	import { scope } from '#lib/scope.svelte.js';

	let query = $state('');
	const search = new NoteSearch(
		() => ({ text: query, workspace: scope.params().workspace }),
		PAGE_SIZES[1]
	);

	/** Notes of one export at most (`MAX_EXPORT` on the hub). */
	const MAX_EXPORT = 500;
	/** The notes picked for an export, across pages and searches. */
	let picked = $state<Record<string, Hit>>({});
	let picking = $state(false);
	let exporting = $state(false);
	let exportError = $state('');
	const pickKey = (hit: Hit) => `${hit.workspace}/${hit.slug}`;
	const pickedCount = $derived(Object.keys(picked).length);
	const allPicked = $derived(search.shown?.every((hit) => picked[pickKey(hit)]) ?? false);

	function togglePick(hit: Hit) {
		const key = pickKey(hit);
		if (picked[key]) delete picked[key];
		else picked[key] = hit;
	}

	function pickAll() {
		const hits = search.shown ?? [];
		if (allPicked) for (const hit of hits) delete picked[pickKey(hit)];
		else for (const hit of hits) picked[pickKey(hit)] = hit;
	}

	/** Picks every note the search found, those of its other pages too. */
	async function pickFound() {
		exportError = '';
		picking = true;
		try {
			for (const hit of await search.all(MAX_EXPORT)) picked[pickKey(hit)] = hit;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else exportError = (e as Error).message;
		} finally {
			picking = false;
		}
	}

	async function runExport() {
		exporting = true;
		exportError = '';
		try {
			const blob = await exportNotes(
				Object.values(picked).map(({ workspace, slug }) => ({ workspace, slug }))
			);
			const link = document.createElement('a');
			link.href = URL.createObjectURL(blob);
			link.download = 'ccdash-notes.zip';
			link.click();
			URL.revokeObjectURL(link.href);
			picked = {};
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else exportError = (e as Error).message;
		} finally {
			exporting = false;
		}
	}

	$effect(() => {
		void live.notes.n;
		void projects.claimsSignature;
		const { workspace } = scope.params();
		if (live.ready) projects.schedule(workspace);
	});

	const workspaces = $derived(
		(projects.data?.workspaces ?? []).filter(
			(w) => w.total > 0 || w.projects.length || w.removed.length
		)
	);
	const requests = $derived(projects.data?.requests ?? []);

	/** A request as the prompt its session shows. */
	const askOf = (r: ProjectRequest): Ask => ({
		id: r.ask,
		agent_id: null,
		at: r.at,
		kind: 'project',
		workspace: r.workspace,
		name: r.name,
		request: r.kind,
		why: r.why,
		removed_at: r.removed_at,
		notes: r.notes
	});
	const sessionOf = (id: string) => live.list.find((s) => s.id === id);

	/** The Restore dialog, with the removed project it was opened for. */
	let restoring = $state(false);
	let restoreIn = $state('');
	let restored = $state<Tombstone | null>(null);
	function restore(ws: string, stone: Tombstone) {
		restoreIn = ws;
		restored = stone;
		restoring = true;
	}

	/** The New project dialog, with the workspace it was opened for. */
	let creating = $state(false);
	let createIn = $state('');
	function newProject(ws = '') {
		createIn = ws;
		creating = true;
	}
</script>

<NewProjectDialog bind:open={creating} workspace={createIn} />
<RestoreProjectDialog bind:open={restoring} ws={restoreIn} stone={restored} />

<div class="@container mx-auto flex max-w-6xl flex-col gap-5 p-3 sm:p-4">
	<div class="flex flex-col gap-2">
		<div class="flex items-center gap-2">
			<Input
				type="search"
				bind:value={query}
				placeholder="Search notes…"
				aria-label="Search notes"
				maxlength={MAX_Q}
				class="max-w-md"
			/>
			<Button
				variant="outline"
				size="sm"
				class="ml-auto"
				needs="projects:manage"
				onclick={() => newProject()}
			>
				<PlusIcon /> New project
			</Button>
		</div>
		<SearchFilters {search} />
	</div>
	{#if search.shown}
		<section class="flex flex-col gap-2">
			<div class="flex flex-wrap items-center gap-2">
				<h2 class="text-base font-semibold">
					{search.searching ? 'Searching…' : `Results (${search.total})`}
				</h2>
				{#if search.shown.length}
					<Button variant="ghost" size="xs" onclick={pickAll}
						>{allPicked ? 'Unpick these' : 'Pick these'}</Button
					>
					{#if search.total > search.shown.length}
						<Button
							variant="ghost"
							size="xs"
							disabled={picking || search.total > MAX_EXPORT}
							title={search.total > MAX_EXPORT
								? `An export takes ${MAX_EXPORT} notes at most`
								: undefined}
							onclick={pickFound}>Pick all {search.total}</Button
						>
					{/if}
				{/if}
				{#if pickedCount}
					<Button size="xs" class="ml-auto" disabled={exporting} onclick={runExport}>
						<DownloadIcon /> Export {plural(pickedCount, 'note')}
					</Button>
					<Button variant="ghost" size="xs" onclick={() => (picked = {})}>Clear</Button>
				{/if}
			</div>
			{#if search.error}<p class="text-xs text-critical" role="alert">{search.error}</p>{/if}
			{#if exportError}<p class="text-xs text-critical" role="alert">{exportError}</p>{/if}
			{#if search.shown.length}
				<ul
					class="divide-y rounded-lg border bg-card transition-opacity"
					class:opacity-60={search.searching}
				>
					{#each search.shown as hit (hit.workspace + hit.slug)}
						<li class="flex min-w-0 items-start">
							<input
								type="checkbox"
								class="mt-2.5 ml-3 accent-primary"
								aria-label="Pick {hit.title}"
								checked={Boolean(picked[pickKey(hit)])}
								onchange={() => togglePick(hit)}
							/>
							<div class="min-w-0 flex-1">
								<NoteRow
									card={hit}
									kind
									workspace
									project
									snippet={hit.snippet}
									onclick={() => notePanel.show(hit.workspace, hit.slug)}
								/>
							</div>
						</li>
					{/each}
				</ul>
				<Pager
					bind:page={search.page}
					bind:size={search.size}
					total={search.total}
					offset={search.offset}
					noun="note"
				/>
			{:else if !search.searching}
				<p class="text-sm text-muted-foreground">Nothing matches.</p>
			{/if}
		</section>
	{:else if search.error}
		<p class="text-sm text-critical" role="alert">{search.error}</p>
	{:else if projects.error}
		<p class="text-sm text-critical" role="alert">{projects.error}</p>
	{:else if !projects.data}
		<p class="text-sm text-muted-foreground">Loading…</p>
	{:else if !workspaces.length}
		<p class="text-sm text-muted-foreground">
			No projects and no notes yet. New project makes a project or adds a directory a machine has;
			sessions write notes with the ccdash tools, and <code>ccdash import memory</code> brings in memory
			files.
		</p>
	{:else}
		{#if requests.length}
			<section class="flex flex-col gap-2" data-testid="project-requests">
				<div class="flex flex-wrap items-baseline gap-2">
					<h2 class="text-base font-semibold">Requests</h2>
					<span class="text-xs text-muted-foreground"
						>{plural(requests.length, 'session asks', 'sessions ask')} for a project</span
					>
				</div>
				<div class="grid grid-cols-1 gap-2 @4xl:grid-cols-2">
					{#each requests as r (r.id)}
						{@const s = sessionOf(r.session)}
						<div class="flex flex-col gap-1">
							<AskCard session={r.session} ask={askOf(r)} />
							<a
								class="truncate px-1 text-xs text-muted-foreground hover:underline"
								href="/sessions/{r.session}"
								>Asked by {s ? label(s) : `session ${r.session.slice(0, 8)}`} on {r.host}</a
							>
						</div>
					{/each}
				</div>
			</section>
		{/if}
		{#each workspaces as w (w.name)}
			<section class="flex flex-col gap-2">
				<div class="flex flex-wrap items-baseline gap-2">
					<a href={projectHref(w.name)} class="text-base font-semibold hover:underline">{w.name}</a>
					<span class="text-xs text-muted-foreground"
						>{plural(w.total, 'note')}{w.flagged.length
							? ` · ${w.flagged.length} flagged`
							: ''}</span
					>
					<DropdownMenu.Root>
						<DropdownMenu.Trigger>
							{#snippet child({ props })}
								<Button variant="ghost" size="xs" class="ml-auto" {...props}>
									<PlusIcon /> New <ChevronDownIcon class="size-3 opacity-60" />
								</Button>
							{/snippet}
						</DropdownMenu.Trigger>
						<DropdownMenu.Content align="end">
							<DropdownMenu.Item onSelect={() => newProject(w.name)} {...needs('projects:manage')}
								>Project</DropdownMenu.Item
							>
							<DropdownMenu.Separator />
							<DropdownMenu.Item {...needs('notes:write')}>
								{#snippet child({ props })}
									<a href={newNoteHref(w.name, 'issue')} {...props}>Issue</a>
								{/snippet}
							</DropdownMenu.Item>
							<DropdownMenu.Item {...needs('notes:write')}>
								{#snippet child({ props })}
									<a href={newNoteHref(w.name, 'memory')} {...props}>Memory</a>
								{/snippet}
							</DropdownMenu.Item>
							<DropdownMenu.Item {...needs('notes:write')}>
								{#snippet child({ props })}
									<a href={newNoteHref(w.name, 'doc')} {...props}>Document</a>
								{/snippet}
							</DropdownMenu.Item>
						</DropdownMenu.Content>
					</DropdownMenu.Root>
				</div>
				{#if w.flagged.length}
					<details class="rounded-lg border border-warning/50 bg-card">
						<summary class="cursor-pointer px-3 py-2 text-sm select-none">
							Flagged <span class="text-muted-foreground">{w.flagged.length}</span>
							<span class="text-xs text-muted-foreground">
								· stale memories: verify, rewrite or archive</span
							>
						</summary>
						<ul class="divide-y border-t">
							{#each w.flagged as c (c.slug)}
								<li>
									<NoteRow
										card={c}
										kind
										project
										reason
										onclick={() => notePanel.show(w.name, c.slug)}
									/>
								</li>
							{/each}
						</ul>
					</details>
				{/if}
				<div class="grid grid-cols-1 gap-2 @xl:grid-cols-2 @5xl:grid-cols-3">
					{#each w.projects as p (p.project ?? '')}
						<ProjectCard ws={w.name} project={p} />
					{/each}
				</div>
				{#if w.removed.length}
					<details class="rounded-lg border bg-card" data-testid="removed-projects">
						<summary class="cursor-pointer px-3 py-2 text-sm select-none">
							Removed <span class="text-muted-foreground">{w.removed.length}</span>
							<span class="text-xs text-muted-foreground">
								· no longer projects in ccdash: each can be restored</span
							>
						</summary>
						<ul class="divide-y border-t">
							{#each w.removed as r (r.name)}
								<li class="flex flex-wrap items-center gap-x-2 gap-y-1 px-3 py-2 text-sm">
									<span class="font-medium">{r.name}</span>
									{#if privacy.isPrivate(w.name, r.name)}
										<LockIcon
											class="size-3.5 shrink-0 text-muted-foreground"
											aria-label="Private"
										/>
									{/if}
									<span class="text-xs text-muted-foreground"
										>{removalText(r.removed_at, r.notes, live.now)}</span
									>
									<Button
										variant="outline"
										size="xs"
										class="ml-auto"
										needs="projects:manage"
										onclick={() => restore(w.name, r)}>Restore…</Button
									>
								</li>
							{/each}
						</ul>
					</details>
				{/if}
			</section>
		{/each}
	{/if}
</div>
