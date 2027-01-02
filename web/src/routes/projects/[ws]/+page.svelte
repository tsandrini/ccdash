<script lang="ts">
	// The workspace as a whole, with the project tabs.
	import ProjectPage from '#lib/components/projects/ProjectPage.svelte';
	import { ownParam } from '#lib/own-param.svelte.js';

	const ws = ownParam('ws');
</script>

<ProjectPage ws={ws.now} project={null} />
