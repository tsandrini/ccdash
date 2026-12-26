<script lang="ts">
	// The archived workspaces, each to be restored or deleted.
	import { Button } from '#lib/components/ui/button/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { removedOn } from '#lib/project-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';
</script>

{#if workspaces.archived.length}
	<details class="rounded-lg border bg-card" data-testid="archived-workspaces">
		<summary class="cursor-pointer px-3 py-2 text-sm select-none">
			Archived workspaces <span class="text-muted-foreground">{workspaces.archived.length}</span>
		</summary>
		<ul class="divide-y border-t">
			{#each workspaces.archived as w (w.id)}
				<li class="flex flex-wrap items-center gap-x-2 gap-y-1 px-3 py-2 text-sm">
					<span class="font-medium">{w.name}</span>
					{#if w.name !== w.id}<span class="font-mono text-xs text-muted-foreground">{w.id}</span
						>{/if}
					<span class="text-xs text-muted-foreground"
						>archived on {removedOn(w.archived_at ?? 0, live.now)} · {plural(
							w.projects,
							'project'
						)}, {plural(w.notes, 'note')}</span
					>
					<span class="ml-auto flex gap-2">
						<Button
							variant="outline"
							size="xs"
							{...workspaces.off}
							onclick={() => workspaces.ask('restore', w.id)}>Restore…</Button
						>
						<Button
							variant="ghost"
							size="xs"
							class="text-destructive"
							{...workspaces.off}
							onclick={() => workspaces.ask('delete', w.id)}>Delete…</Button
						>
					</span>
				</li>
			{/each}
		</ul>
	</details>
{/if}
