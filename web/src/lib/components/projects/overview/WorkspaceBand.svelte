<script lang="ts">
	// The head of a workspace on the Projects page, and its root: no project
	// among the others but what they are in. In the workspace's colour, with
	// what goes on at the root, the notes that belong to no single project,
	// and the way to the workspace's settings.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import PlayIcon from '@lucide/svelte/icons/play';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import SettingsIcon from '@lucide/svelte/icons/settings';
	import { goto } from '$app/navigation';
	import { needs } from '#lib/access.svelte.js';
	import type { WorkspaceProjects } from '#lib/api/types.js';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import WsTile, { wsHue } from '#lib/components/shell/WsTile.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { plural } from '#lib/format.js';
	import { noHost } from '#lib/issue-menu.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { Menu } from '#lib/menu.js';
	import { newNoteHref, projectHref } from '#lib/notes.js';
	import { projectMenu } from '#lib/session-menu.js';
	import { ago } from '#lib/side-list.js';
	import { starter } from '#lib/starter.svelte.js';
	import { workspaceMenu } from '#lib/workspace-menu.js';
	import Going from './Going.svelte';
	import type { Standing } from './standing.js';

	let {
		w,
		own,
		open,
		onnew,
		onopen
	}: {
		w: WorkspaceProjects;
		/** How its root stands; none when nothing was ever filed there. */
		own: Standing | undefined;
		/** What is unfolded under it. */
		open: 'flagged' | 'removed' | null;
		/** New project in it. */
		onnew: (ws: string) => void;
		onopen: (what: 'flagged' | 'removed') => void;
	} = $props();

	const name = $derived(live.wsName(w.name));
	const href = $derived(projectHref(w.name));
	const count = $derived(w.projects.filter((p) => p.project !== null).length);
	const menu = (): Menu => {
		const own = workspaceMenu(w.name);
		const start = projectMenu(w.name, null, name)?.groups[0] ?? [];
		return { ...own, groups: [start, ...own.groups] };
	};
	const LINK = 'relative z-[1] shrink-0 hover:text-foreground hover:underline pointer-coarse:py-1';
</script>

<header
	class="ws-band relative mb-2 flex items-start gap-3 rounded-xl border px-3 py-2.5 transition-colors hover:border-foreground/25 data-menu-open:border-ring @2xl:items-center"
	style:--ws="oklch(0.56 0.14 {wsHue(w.name)})"
	data-testid="workspace-band-{w.name}"
	{@attach contextMenu(menu)}
>
	<WsTile id={w.name} class="size-9 rounded-lg text-base" />
	<div class="flex min-w-0 flex-1 flex-col gap-0.5">
		<div class="flex min-w-0 flex-wrap items-baseline gap-x-2.5">
			<h2 class="min-w-0 truncate text-base font-semibold">
				<a {href} class="after:absolute after:inset-0 after:rounded-xl">{name}</a>
			</h2>
			<span class="flex flex-wrap items-baseline gap-x-2.5 text-xs text-muted-foreground">
				<span class="shrink-0">{plural(count, 'project')}</span>
				{#if own?.open}
					<span class="shrink-0 tabular-nums @3xl:hidden"
						>{#if own.high}<span class="mr-1.5 text-permission">{own.high} high</span
							>{/if}{own.open} open</span
					>
				{/if}
				{#if w.flagged.length}
					<button
						type="button"
						class={LINK}
						aria-expanded={open === 'flagged'}
						title="Stale memories: verify, rewrite or archive"
						onclick={() => onopen('flagged')}
						>{plural(w.flagged.length, 'memory', 'memories')} to check</button
					>
				{/if}
				{#if w.removed.length}
					<button
						type="button"
						class={LINK}
						aria-expanded={open === 'removed'}
						onclick={() => onopen('removed')}>{w.removed.length} removed</button
					>
				{/if}
			</span>
		</div>
		<div
			class="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-muted-foreground @2xl:flex-nowrap"
			title="Of the workspace as a whole, in no single project"
		>
			{#if own?.going.length}
				{#each own.going.slice(0, 3) as row (row.id)}<Going {row} />{/each}
			{:else if own?.last}
				<span class="min-w-0 truncate">{own.last}</span>
			{:else}
				<span>Nothing filed for the workspace as a whole yet</span>
			{/if}
		</div>
	</div>
	{#if own && (own.open || own.touched)}
		<span
			class="hidden shrink-0 items-baseline gap-2 text-xs text-muted-foreground tabular-nums @3xl:flex"
			title="Of the workspace as a whole, in no single project"
		>
			{#if own.high}<span class="text-permission">{own.high} high</span>{/if}
			{#if own.open}<span>{own.open} open</span>{/if}
			{#if own.touched}<span>{ago(live.now - own.touched)}</span>{/if}
		</span>
	{/if}
	<span class="relative z-[1] flex shrink-0 items-center gap-0.5">
		<Button
			variant="ghost"
			size="icon-sm"
			class="hidden @2xl:inline-flex"
			needs="sessions:launch"
			disabled={Boolean(noHost())}
			aria-label="Start a session at the root of {name}"
			title={noHost() ?? 'Start a session at the workspace root'}
			onclick={() => starter.show({ ws: w.name, project: null })}><PlayIcon /></Button
		>
		<Button
			variant="ghost"
			size="icon-sm"
			href="{href}?tab=settings"
			aria-label="Settings of {name}"
			title="Settings of the workspace"><SettingsIcon /></Button
		>
		<DropdownMenu.Root>
			<DropdownMenu.Trigger>
				{#snippet child({ props })}
					<Button
						variant="ghost"
						size="sm"
						class="hidden @2xl:inline-flex"
						aria-label="New in {name}"
						{...props}
					>
						<PlusIcon /> New <ChevronDownIcon class="size-3 opacity-60" />
					</Button>
				{/snippet}
			</DropdownMenu.Trigger>
			<DropdownMenu.Content align="end">
				<DropdownMenu.Item onSelect={() => onnew(w.name)} {...needs('projects:manage')}
					>Project</DropdownMenu.Item
				>
				<DropdownMenu.Separator />
				{#each [['issue', 'Issue'], ['memory', 'Memory'], ['doc', 'Document']] as const as [kind, called] (kind)}
					<DropdownMenu.Item
						{...needs('notes:write')}
						onSelect={() => goto(newNoteHref(w.name, kind))}>{called}</DropdownMenu.Item
					>
				{/each}
			</DropdownMenu.Content>
		</DropdownMenu.Root>
		<MoreButton label="More for {name}" {menu} />
	</span>
</header>

<style>
	.ws-band {
		background: linear-gradient(
			100deg,
			color-mix(in oklab, var(--ws) 20%, var(--card)),
			color-mix(in oklab, var(--ws) 5%, var(--card)) 55%
		);
		border-color: color-mix(in oklab, var(--ws) 35%, var(--border));
	}
</style>
