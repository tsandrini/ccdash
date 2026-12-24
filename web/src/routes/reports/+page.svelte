<script lang="ts">
	// Every report in the scope as the panel's table, newest first. A report
	// opens in its viewer.
	import ReportsTable from '#lib/components/reports/ReportsTable.svelte';
	import { reportsView } from '#lib/reports.js';
	import { scope } from '#lib/scope.svelte.js';
	import { ViewState } from '#lib/view.svelte.js';

	const view = new ViewState('reports', reportsView());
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

	<ReportsTable bind:view={view.value} workspace={scope.params().workspace} />
</div>
