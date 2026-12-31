<script lang="ts">
	// The Worktrees area: every worktree the machines report, on one page.
	// By task (the panel's table: one row per worktree, its copies as chips)
	// or by machine (what each holds, how its worktree units stand in the
	// sync). The bar's workspaces and machine narrow both; the view, the
	// search, the filters, the sorting and the page are kept in the address
	// and, for a return through the rail, per tab of the browser.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import ComputerIcon from '@lucide/svelte/icons/computer';
	import RowsIcon from '@lucide/svelte/icons/rows-3';
	import { PAGE_SIZES } from '#lib/components/data-table/Pager.svelte';
	import WorktreeMachines from '#lib/components/worktrees/WorktreeMachines.svelte';
	import WorktreeTable from '#lib/components/worktrees/WorktreeTable.svelte';
	import { scope } from '#lib/scope.svelte.js';
	import { ViewState } from '#lib/view.svelte.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { holdsWork, tasksOf } from '#lib/worktrees.js';
	import InBar from '#lib/components/shell/InBar.svelte';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import Views from '#lib/components/shell/Views.svelte';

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
			.filter((t) => !current.hosts.length || t.copies.some((c) => current.hosts.includes(c.host)))
	);
	const withWork = $derived(tasks.filter(holdsWork).length);
</script>

<svelte:head>
	<title>Worktrees · ccdash</title>
</svelte:head>

<div class="mx-auto flex w-full max-w-7xl flex-col gap-4 p-4">
	<PageHead
		title="Worktrees"
		figure={store.hosts === null
			? undefined
			: [String(tasks.length), withWork ? `${withWork} with work to land` : '']
					.filter(Boolean)
					.join(' · ')}
		about="Where sessions change a repository without touching its base checkout."
	/>
	<InBar place="views">
		<Views
			label="View"
			views={VIEWS}
			now={view.value.view}
			onpick={(id) => (view.value.view = id as typeof view.value.view)}
		/>
	</InBar>

	{#if view.value.view === 'machines'}
		<WorktreeMachines
			ws={current.ws}
			hosts={current.hosts}
			bind:search={view.value.q}
			bind:repos={view.value.repo}
			bind:states={view.value.state}
		/>
	{:else}
		<WorktreeTable
			ws={current.ws}
			hosts={current.hosts}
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
