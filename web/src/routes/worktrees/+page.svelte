<script lang="ts">
	// The Worktrees area: every worktree the machines report, on one page.
	// By task (the panel's table: one row per worktree, its copies as chips)
	// or by machine (what each holds, how its worktree units stand in the
	// sync). The bar's workspaces and machine narrow both; the view, the
	// search, the filters, the sorting and the page are kept in the address
	// and, for a return through the sidebar, per tab of the browser.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import ComputerIcon from '@lucide/svelte/icons/computer';
	import RowsIcon from '@lucide/svelte/icons/rows-3';
	import { PAGE_SIZES } from '#lib/components/data-table/DataTable.svelte';
	import WorktreeMachines from '#lib/components/worktrees/WorktreeMachines.svelte';
	import WorktreeTable from '#lib/components/worktrees/WorktreeTable.svelte';
	import { plural } from '#lib/format.js';
	import { scope } from '#lib/scope.svelte.js';
	import { cn } from '#lib/utils.js';
	import { ViewState } from '#lib/view.svelte.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { holdsWork, tasksOf } from '#lib/worktrees.js';

	const VIEWS = [
		{ id: 'tasks', label: 'By task', icon: RowsIcon },
		{ id: 'machines', label: 'By machine', icon: ComputerIcon }
	] as const;

	const view = new ViewState('worktrees', {
		view: 'tasks',
		q: '',
		repo: [] as string[],
		state: [] as string[],
		sort: '-changed',
		page: 1,
		size: PAGE_SIZES[0] as number,
		cols: [] as string[]
	});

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
	const withWork = $derived(tasks.filter(holdsWork).length);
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
		<div class="ml-auto flex rounded-md border p-0.5" role="tablist" aria-label="View">
			{#each VIEWS as v (v.id)}
				<button
					type="button"
					role="tab"
					aria-selected={view.value.view === v.id}
					class={cn(
						'inline-flex items-center gap-1.5 rounded px-2 py-1 text-sm',
						view.value.view === v.id
							? 'bg-sidebar-accent font-medium'
							: 'text-muted-foreground hover:text-foreground'
					)}
					onclick={() => (view.value.view = v.id)}
				>
					<v.icon class="size-4" aria-hidden="true" />
					{v.label}
				</button>
			{/each}
		</div>
	</header>

	{#if view.value.view === 'machines'}
		<WorktreeMachines
			ws={current.ws}
			host={current.host || null}
			bind:search={view.value.q}
			bind:repos={view.value.repo}
			bind:states={view.value.state}
		/>
	{:else}
		<WorktreeTable
			ws={current.ws}
			host={current.host || null}
			bind:search={view.value.q}
			bind:repos={view.value.repo}
			bind:states={view.value.state}
			bind:sort={view.value.sort}
			bind:page={view.value.page}
			bind:size={view.value.size}
			bind:hidden={view.value.cols}
		/>
	{/if}
</div>
