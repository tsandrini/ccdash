<script lang="ts">
	// What a hub without a workspace shows in the place of them.
	import FolderPlusIcon from '@lucide/svelte/icons/folder-plus';
	import { Button } from '#lib/components/ui/button/index.js';
	import { DOCS_WORKSPACES } from '#lib/docs.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let { oncreate }: { oncreate: () => void } = $props();
</script>

<section
	class="flex flex-col items-start gap-3 rounded-lg border border-dashed p-6 text-sm"
	data-testid="no-workspaces"
>
	<div class="flex max-w-prose flex-col gap-1">
		<h2 class="text-base font-semibold">No workspace yet</h2>
		<p class="text-muted-foreground">
			A workspace is a directory on your machines that holds projects. Sessions in it share notes,
			issues and reports; until there is one, the knowledge tools refuse every session.
			<a class="underline underline-offset-2" href={DOCS_WORKSPACES}>How workspaces work</a>
		</p>
	</div>
	<Button size="sm" {...workspaces.off} onclick={oncreate}><FolderPlusIcon /> New workspace</Button>
</section>
