<script lang="ts">
	// Rows in a card, the first few of them; the rest is a click away.
	import type { Snippet } from 'svelte';

	let {
		children,
		rest = 0,
		more
	}: { children: Snippet; rest?: number; more?: () => void } = $props();
</script>

<div class="overflow-hidden rounded-xl border bg-card">
	<ul class="divide-y">{@render children()}</ul>
	{#if rest > 0}
		<button
			type="button"
			class="w-full border-t px-3 py-1.5 text-left text-xs text-muted-foreground hover:bg-accent/50 hover:text-foreground pointer-coarse:py-2.5"
			onclick={more}>{rest} more</button
		>
	{/if}
</div>
