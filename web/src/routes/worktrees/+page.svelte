<script lang="ts">
	// The Worktrees area: every worktree the machines report, on one page.
	// By task (one row per worktree, its copies as chips) or by machine
	// (what each holds, how its worktree units stand in the sync). The bar's
	// workspaces and machine narrow both; the view and the repository
	// are in the address.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import ComputerIcon from '@lucide/svelte/icons/computer';
	import RowsIcon from '@lucide/svelte/icons/rows-3';
	import { SmartSelect, type Choice } from '#lib/components/ui/smart-select/index.js';
	import WorktreeMachines from '#lib/components/worktrees/WorktreeMachines.svelte';
	import WorktreeTable from '#lib/components/worktrees/WorktreeTable.svelte';
	import { plural } from '#lib/format.js';
	import { scope } from '#lib/scope.svelte.js';
	import { cn } from '#lib/utils.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { holdsWork, tasksOf } from '#lib/worktrees.js';

	const VIEWS = [
		{ id: 'tasks', label: 'By task', icon: RowsIcon },
		{ id: 'machines', label: 'By machine', icon: ComputerIcon }
	] as const;

	const view = $derived(page.url.searchParams.get('view') === 'machines' ? 'machines' : 'tasks');
	const repo = $derived(page.url.searchParams.get('repo') ?? '');

	// NOTE: `/worktrees?host=…&path=…` was one worktree's page before the area
	$effect(() => {
		if (page.url.searchParams.has('path'))
			goto(`/worktrees/view${page.url.search}`, { replace: true });
	});

	const store = useWorktrees();
	const current = $derived(scope.current);
	const tasks = $derived(
		tasksOf(store.copies)
			.filter((t) => !current.ws.length || current.ws.includes(t.workspace))
			.filter((t) => !current.host || t.copies.some((c) => c.host === current.host))
	);
	const repos = $derived.by((): Choice[] => {
		const counts: Record<string, number> = {};
		for (const t of tasks) {
			const key = `${t.workspace}/${t.project ?? '.'}`;
			counts[key] = (counts[key] ?? 0) + 1;
		}
		return [
			{ value: '', label: 'Every repository', meta: String(tasks.length) },
			...Object.entries(counts)
				.sort(([a], [b]) => a.localeCompare(b))
				.map(([value, n]) => ({ value, label: value, meta: String(n) }))
		];
	});
	const withWork = $derived(tasks.filter(holdsWork).length);

	function set(key: string, value: string) {
		const url = new URL(page.url.href);
		if (value) url.searchParams.set(key, value);
		else url.searchParams.delete(key);
		goto(`${url.pathname}${url.search}`, { replace: true, reset: false });
	}
</script>

<svelte:head>
	<title>Worktrees · ccdash</title>
</svelte:head>

<div class="mx-auto flex w-full max-w-7xl flex-col gap-4 p-4">
	<header class="flex flex-wrap items-center gap-x-3 gap-y-2">
		<div class="flex flex-col">
			<h1 class="text-lg font-semibold">Worktrees</h1>
			<p class="text-sm text-muted-foreground">
				{#if store.hosts === null}
					Where sessions change a repository without touching its base checkout.
				{:else}
					{plural(tasks.length, 'worktree')}{withWork ? `, ${withWork} with work to land` : ''}
					{current.host ? `on ${current.host}` : ''}
				{/if}
			</p>
		</div>
		<div class="ml-auto flex flex-wrap items-center gap-2">
			{#if view === 'tasks' && repos.length > 2}
				<SmartSelect
					value={repo}
					options={repos}
					label="Repository"
					class="h-8 w-56 text-sm"
					onchange={(value) => set('repo', value)}
				/>
			{/if}
			<div class="flex rounded-md border p-0.5" role="tablist" aria-label="View">
				{#each VIEWS as v (v.id)}
					<button
						type="button"
						role="tab"
						aria-selected={view === v.id}
						class={cn(
							'inline-flex items-center gap-1.5 rounded px-2 py-1 text-sm',
							view === v.id
								? 'bg-sidebar-accent font-medium'
								: 'text-muted-foreground hover:text-foreground'
						)}
						onclick={() => set('view', v.id === 'tasks' ? '' : v.id)}
					>
						<v.icon class="size-4" aria-hidden="true" />
						{v.label}
					</button>
				{/each}
			</div>
		</div>
	</header>

	{#if view === 'machines'}
		<WorktreeMachines ws={current.ws} host={current.host || null} />
	{:else}
		<WorktreeTable ws={current.ws} host={current.host || null} {repo} />
	{/if}
</div>
