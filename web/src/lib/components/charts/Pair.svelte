<script lang="ts">
	// Two figures side by side when there is room; one under the other while
	// a table of many columns is open in one (`TableView`), which half the
	// width cannot hold.
	import type { Snippet } from 'svelte';

	let { children }: { children: Snippet } = $props();
</script>

<div
	class="grid grid-cols-[repeat(auto-fit,minmax(min(100%,21rem),1fr))] gap-3 has-[details[data-wide][open]]:grid-cols-1"
>
	{@render children()}
</div>
