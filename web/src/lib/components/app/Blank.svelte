<script lang="ts">
	// A page with nothing on it but a line that says so.
	import type { Snippet } from 'svelte';

	let { children }: { children: Snippet } = $props();
</script>

<div class="flex h-full items-center justify-center p-6" data-testid="blank">
	<p class="max-w-sm text-center text-sm text-muted-foreground">{@render children()}</p>
</div>
