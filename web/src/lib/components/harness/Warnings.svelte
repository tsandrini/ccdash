<script lang="ts">
	// What the hub says of a version's files though it takes them: a
	// frontmatter it could not check, a value YAML reads otherwise,
	// characters a reader does not see.
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';

	let { warnings }: { warnings: string[] } = $props();
</script>

{#if warnings.length}
	<ul
		class="flex flex-col gap-1 rounded-md border border-warning/60 bg-warning/10 p-2 text-xs"
		role="alert"
		data-testid="harness-warnings"
	>
		{#each warnings as warning (warning)}
			<li class="flex items-start gap-1.5">
				<TriangleAlertIcon class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
				<span>{warning}</span>
			</li>
		{/each}
	</ul>
{/if}
