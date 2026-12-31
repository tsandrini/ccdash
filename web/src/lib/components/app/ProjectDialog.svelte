<script lang="ts">
	// Puts a session under another project (`lib/project-mover.svelte.ts`):
	// the workspace's projects to pick from, and what changes with the one
	// that is picked before anything does. Mounted once in the shell.
	import CheckIcon from '@lucide/svelte/icons/check';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { ofDirectory, offers } from '#lib/project-move.js';
	import { projectMover } from '#lib/project-mover.svelte.js';
	import { label } from '#lib/session.js';
	import { cn } from '#lib/utils.js';
	import SheetDialog from './SheetDialog.svelte';

	/** Lists longer than this can be searched. */
	const SEARCH_FROM = 8;
	/** What is picked for "as its directory says": no project is called that. */
	const DIRECTORY = '';

	const asked = $derived(projectMover.asked);
	// NOTE: as it is now: Claude may have claimed a project meanwhile
	const s = $derived(asked && (live.sessions.get(asked.id) ?? asked));
	const now = $derived(s?.project ?? null);
	const list = $derived(
		s?.workspace && projectMover.targets ? offers(projectMover.targets, s.workspace, s.host) : null
	);
	const directory = $derived(
		s?.workspace && projectMover.targets
			? ofDirectory(projectMover.targets, { host: s.host, workspace: s.workspace, cwd: s.cwd })
			: undefined
	);
	/** Its directory would say something else than what was picked for it. */
	const offersDirectory = $derived(Boolean(s?.project_pinned) && directory !== now);

	let picked = $state<string | null>(null);
	let query = $state('');
	$effect(() => {
		// NOTE: also when the same session is asked again
		if (!projectMover.open || !asked) return;
		picked = null;
		query = '';
	});
	const shown = $derived(
		(list ?? []).filter((p) => p.name.toLowerCase().includes(query.trim().toLowerCase()))
	);
	/** Where it would be; undefined while nothing is picked, or it is not known. */
	const next = $derived(picked === null ? undefined : picked === DIRECTORY ? directory : picked);
	const others = (project: string | null) =>
		live.list.filter(
			(o) =>
				o.id !== s?.id &&
				o.activity !== 'gone' &&
				o.workspace === s?.workspace &&
				(o.project ?? null) === project
		).length;
	const workspace = $derived(s?.workspace ? live.wsName(s.workspace) : '');
	const called = (project: string | null) => project ?? `no project (${workspace} itself)`;
</script>

{#snippet row(value: string, name: string, hint: string, meta: string, current = false)}
	{@const on = picked === value}
	<label
		class={cn(
			'flex min-w-0 cursor-pointer items-center gap-2 rounded-md px-2.5 py-1.5 has-focus-visible:ring-2 has-focus-visible:ring-ring',
			on ? 'bg-accent text-accent-foreground' : 'hover:bg-accent/50',
			current && 'cursor-default hover:bg-transparent'
		)}
	>
		<input
			type="radio"
			class="sr-only"
			name="project"
			{value}
			checked={on}
			disabled={current || projectMover.busy}
			onchange={() => (picked = value)}
		/>
		<CheckIcon class={cn('size-4 shrink-0', !on && 'invisible')} aria-hidden="true" />
		<span class={cn('truncate font-medium', current && 'text-muted-foreground')}>{name}</span>
		{#if hint}<span class="truncate text-xs text-muted-foreground">{hint}</span>{/if}
		<span class="ml-auto shrink-0 text-xs text-muted-foreground">{current ? 'now' : meta}</span>
	</label>
{/snippet}

<SheetDialog
	bind:open={projectMover.open}
	title="Change the project"
	class="sm:w-[min(96vw,32rem)]"
	data-testid="project-dialog"
>
	{#snippet description()}
		{#if s}<span class="font-medium text-foreground">{label(s)}</span> is in {called(
				now
			)}{s.project_pinned || directory !== now ? '' : ', by its directory'}.{/if}
	{/snippet}

	{#if s}
		<form
			id="project-move"
			class="flex flex-col gap-3"
			onsubmit={(e) => {
				e.preventDefault();
				if (picked !== null) void projectMover.move(picked || null);
			}}
		>
			{#if list && list.length > SEARCH_FROM}
				<Input bind:value={query} placeholder="Filter projects" aria-label="Filter projects" />
			{/if}
			<div
				class="-mx-2 flex max-h-72 flex-col gap-0.5 overflow-y-auto px-0.5 py-0.5"
				role="radiogroup"
				aria-label="Project"
			>
				{#if list}
					{#each shown as p (p.name)}
						{@const n = others(p.name)}
						{@render row(
							p.name,
							p.name,
							p.here ? '' : `not on ${s.host}`,
							n ? plural(n, 'other session') : '',
							p.name === now
						)}
					{:else}
						<p class="px-2.5 py-1.5 text-muted-foreground">
							{query ? 'No project is called that.' : `${workspace} has no projects.`}
						</p>
					{/each}
					{#if offersDirectory && !query}
						{@render row(
							DIRECTORY,
							'As its directory says',
							directory === undefined ? '' : called(directory),
							''
						)}
					{/if}
				{:else if !projectMover.error}
					<p class="px-2.5 py-1.5 text-muted-foreground" role="status">Reading the projects…</p>
				{/if}
			</div>
			<div class="border-t pt-3 text-xs leading-relaxed text-muted-foreground">
				{#if picked === null}
					<p>
						A project is where a session's notes go and whose other sessions it hears about. Pick
						one to see what changes.
					</p>
				{:else}
					{@const to = next === undefined ? 'its directory’s project' : called(next)}
					{@const met = next === undefined ? 0 : others(next)}
					<ul class="flex list-disc flex-col gap-1 pl-4" data-testid="project-changes">
						<li>
							<strong class="font-medium text-foreground">Notes:</strong> new issues, memories and
							progress go to {to}. What it already wrote stays where it is.
						</li>
						<li>
							<strong class="font-medium text-foreground">Other sessions:</strong> it hears about
							those of {to}{met ? ` (${met} now)` : ''} instead of those of {called(now)}, and they
							about it.
						</li>
						<li>
							<strong class="font-medium text-foreground">Figures:</strong> all of its time and cost
							counts for {to}, including what it has used so far.
						</li>
						<li>
							<strong class="font-medium text-foreground">Unchanged:</strong> its directory, machine
							and conversation. It is not restarted: Claude gets {next ? `${next}'s` : 'the other'} notes
							when the session next starts or compacts.
						</li>
					</ul>
				{/if}
			</div>
		</form>
	{/if}

	{#snippet notice()}
		{#if projectMover.error}
			<p class="py-2 text-sm text-critical" role="alert">{projectMover.error}</p>
		{/if}
	{/snippet}

	{#snippet footer()}
		<Button variant="outline" onclick={() => (projectMover.open = false)}>Cancel</Button>
		<Button
			type="submit"
			form="project-move"
			disabled={picked === null || projectMover.busy}
			needs="sessions:manage"
			>{picked ? `Move to ${picked}` : picked === null ? 'Move' : 'Follow the directory'}</Button
		>
	{/snippet}
</SheetDialog>
