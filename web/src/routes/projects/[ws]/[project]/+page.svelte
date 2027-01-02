<script lang="ts">
	// One project of a workspace, with its tabs.
	import ProjectPage from '#lib/components/projects/ProjectPage.svelte';
	import { ownParam } from '#lib/own-param.svelte.js';

	const ws = ownParam('ws');
	const project = ownParam('project');
</script>

<ProjectPage ws={ws.now} project={project.now} />
