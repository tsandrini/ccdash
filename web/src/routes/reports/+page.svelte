<script lang="ts">
	// Every report in the scope as the panel's table, newest first: the
	// table searches the titles, summaries, projects and abstracts as they
	// are typed. A report opens in its viewer.
	import ReportsTable from '#lib/components/reports/ReportsTable.svelte';
	import { Reports } from '#lib/reports.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { ViewState } from '#lib/view.svelte.js';

	const view = new ViewState('reports', {
		q: '',
		sort: '-made',
		page: 1,
		size: 25,
		ws: [] as string[],
		project: [] as string[],
		when: [] as string[],
		archived: false,
		cols: ['size', 'host', 'version'] as string[]
	});

	const reports = new Reports(() => ({ workspace: scope.params().workspace }));
</script>

<svelte:head>
	<title>Reports · ccdash</title>
</svelte:head>

<div class="mx-auto flex max-w-6xl flex-col gap-4 p-3 sm:p-4">
	<header class="min-w-0">
		<h1 class="text-lg font-semibold">Reports</h1>
		<p class="max-w-prose text-sm text-muted-foreground">
			The HTML reports sessions published with the <code>ccdash:report</code> skill. Each opens in its
			viewer with its abstract.
		</p>
	</header>

	{#if reports.error}
		<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
			{reports.error}
		</p>
	{/if}

	<ReportsTable
		reports={reports.list ?? []}
		loading={!reports.list && !reports.error}
		emptyText={reports.error && !reports.list
			? 'The hub did not list the reports: see above.'
			: undefined}
		bind:search={view.value.q}
		bind:sort={view.value.sort}
		bind:page={view.value.page}
		bind:size={view.value.size}
		bind:workspaces={view.value.ws}
		bind:projects={view.value.project}
		bind:periods={view.value.when}
		bind:archived={view.value.archived}
		bind:hidden={view.value.cols}
	/>
</div>
