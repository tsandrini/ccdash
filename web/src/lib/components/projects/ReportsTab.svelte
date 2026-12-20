<script lang="ts">
	// The reports of a workspace, or of one project of it, in the Reports
	// table: searched, filtered, sorted and paged as in the Reports area,
	// with the view kept while the page is open.
	import ReportsTable from '#lib/components/reports/ReportsTable.svelte';
	import { Reports } from '#lib/reports.svelte.js';

	let { ws, project }: { ws: string; project: string | null } = $props();

	let search = $state('');
	let sort = $state('-made');
	let page = $state(1);
	let size = $state(25);
	let projects = $state<string[]>([]);
	let periods = $state<string[]>([]);
	let archived = $state(false);
	let hidden = $state<string[]>(['size', 'host', 'version']);

	const reports = new Reports(() => ({ workspace: ws, project: project ?? undefined }));
</script>

<section class="flex min-w-0 flex-col gap-3" data-testid="reports-place">
	{#if reports.error}
		<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
			{reports.error}
		</p>
	{/if}
	<ReportsTable
		reports={reports.list ?? []}
		loading={!reports.list && !reports.error}
		oneProject={project !== null}
		emptyText={reports.error && !reports.list
			? 'The hub did not list the reports: see above.'
			: `No reports yet. A session publishes one with the ccdash:report skill (report_publish); it then shows here and under Reports.`}
		bind:search
		bind:sort
		bind:page
		bind:size
		bind:projects
		bind:periods
		bind:archived
		bind:hidden
	/>
</section>
