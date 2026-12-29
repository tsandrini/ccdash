<script lang="ts">
	// A workspace on the Projects page: a frame with its name, its menu and
	// what belongs to it as a whole, and in it a card per project; below
	// them the removed ones, each to be restored.
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { workspaceMenu } from '#lib/workspace-menu.js';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import FoldersIcon from '@lucide/svelte/icons/folders';
	import LockIcon from '@lucide/svelte/icons/lock';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { needs } from '#lib/access.svelte.js';
	import type { Tombstone, WorkspaceProjects } from '#lib/api/types.js';
	import NoteRow from '#lib/components/notes/NoteRow.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { newNoteHref, projectHref } from '#lib/notes.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { privacy } from '#lib/private.svelte.js';
	import { removalText } from '#lib/project-registry.js';
	import ProjectCard from './ProjectCard.svelte';
	import WorkspaceStrip from './WorkspaceStrip.svelte';

	let {
		w,
		onnew,
		onrestore
	}: {
		w: WorkspaceProjects;
		/** New project in it. */
		onnew: () => void;
		onrestore: (removed: Tombstone) => void;
	} = $props();

	const own = $derived(w.projects.find((p) => p.project === null) ?? null);
	const listed = $derived(w.projects.filter((p) => p.project !== null));
	const name = $derived(live.wsName(w.name));
</script>

<section
	class="overflow-hidden rounded-xl border bg-muted/30"
	aria-label="Workspace {name}"
	data-testid="workspace-{w.name}"
>
	<header
		class="flex flex-wrap items-center gap-x-2.5 gap-y-1 border-b bg-muted/60 px-3 py-2 data-menu-open:bg-muted"
		{@attach contextMenu(() => workspaceMenu(w.name))}
	>
		<FoldersIcon class="size-4.5 shrink-0 text-muted-foreground" aria-hidden="true" />
		<h2 class="min-w-0 truncate text-lg font-semibold">
			<a href={projectHref(w.name)} class="hover:underline">{name}</a>
		</h2>
		<span class="text-xs text-muted-foreground"
			>{plural(listed.length, 'project')} · {plural(w.total, 'note')}{w.flagged.length
				? ` · ${w.flagged.length} flagged`
				: ''}</span
		>
		<span class="ml-auto flex items-center gap-1">
			<DropdownMenu.Root>
				<DropdownMenu.Trigger>
					{#snippet child({ props })}
						<Button variant="ghost" size="xs" {...props}>
							<PlusIcon /> New <ChevronDownIcon class="size-3 opacity-60" />
						</Button>
					{/snippet}
				</DropdownMenu.Trigger>
				<DropdownMenu.Content align="end">
					<DropdownMenu.Item onSelect={onnew} {...needs('projects:manage')}
						>Project</DropdownMenu.Item
					>
					<DropdownMenu.Separator />
					{#each [['issue', 'Issue'], ['memory', 'Memory'], ['doc', 'Document']] as const as [kind, called] (kind)}
						<DropdownMenu.Item {...needs('notes:write')}>
							{#snippet child({ props })}
								<a href={newNoteHref(w.name, kind)} {...props}>{called}</a>
							{/snippet}
						</DropdownMenu.Item>
					{/each}
				</DropdownMenu.Content>
			</DropdownMenu.Root>
			<MoreButton label="More for {live.wsName(w.name)}" menu={() => workspaceMenu(w.name)} />
		</span>
	</header>
	<WorkspaceStrip ws={w.name} {own} />
	<div class="flex flex-col gap-2 p-2">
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
			{#each listed as p (p.project)}
				<ProjectCard ws={w.name} project={p} />
			{:else}
				<div
					class="col-span-full flex flex-wrap items-center gap-2 rounded-lg border border-dashed px-3 py-2.5 text-sm text-muted-foreground"
				>
					No projects in it yet.
					<Button variant="outline" size="xs" needs="projects:manage" onclick={onnew}
						><PlusIcon /> New project</Button
					>
				</div>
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
								<LockIcon class="size-3.5 shrink-0 text-muted-foreground" aria-label="Private" />
							{/if}
							<span class="text-xs text-muted-foreground"
								>{removalText(r.removed_at, r.notes, live.now)}</span
							>
							<Button
								variant="outline"
								size="xs"
								class="ml-auto"
								needs="projects:manage"
								onclick={() => onrestore(r)}>Restore…</Button
							>
						</li>
					{/each}
				</ul>
			</details>
		{/if}
	</div>
</section>
