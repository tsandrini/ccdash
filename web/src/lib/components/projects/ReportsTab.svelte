<script lang="ts">
	// The reports of a workspace, or of one project of it, in the Reports
	// table: searched, filtered, sorted and paged as in the Reports area,
	// with the view kept while the page is open.
	import ReportsTable from '#lib/components/reports/ReportsTable.svelte';
	import { reportsView } from '#lib/reports.js';

	let { ws, project }: { ws: string; project: string | null } = $props();

	let view = $state(reportsView());
</script>

<div data-testid="reports-place">
	<ReportsTable
		bind:view
		workspace={ws}
		project={project ?? undefined}
		emptyText="No reports yet. A session publishes one with the ccdash:report skill (report_publish); it then shows here and under Reports."
	/>
</div>
