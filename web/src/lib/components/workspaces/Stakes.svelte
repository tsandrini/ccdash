<script lang="ts">
	// What the hub keeps of a workspace, in figures: what an archive puts
	// away and a deletion takes.
	import type { WorkspaceDetail } from '#lib/api/types.js';
	import { plural } from '#lib/format.js';
	import { stakeRows } from '#lib/workspace-registry.js';

	let { view, tone = 'plain' }: { view: WorkspaceDetail; tone?: 'plain' | 'loss' } = $props();

	const rows = $derived(stakeRows(view.stakes));
</script>

{#if rows.length}
	<ul class="grid grid-cols-2 gap-1.5 sm:grid-cols-4" data-testid="workspace-stakes">
		{#each rows as row (row.what)}
			<li
				class="flex flex-col rounded-lg border px-2.5 py-1.5 {tone === 'loss'
					? 'border-destructive/30 bg-destructive/5'
					: 'bg-card'}"
			>
				<span class="text-base font-semibold tabular-nums">{row.n}</span>
				<span class="text-xs text-muted-foreground">{row.what}</span>
			</li>
		{/each}
	</ul>
{:else}
	<p class="text-sm text-muted-foreground">ccdash keeps nothing in it.</p>
{/if}
{#if view.hidden}
	<p class="text-xs text-muted-foreground">
		{plural(view.hidden, 'private project')} this device does not show {view.hidden === 1
			? 'is'
			: 'are'} counted too.
	</p>
{/if}
