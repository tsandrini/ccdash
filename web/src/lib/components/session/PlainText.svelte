<script lang="ts">
	// A text that is no markdown (a prompt, a message between sessions) as it
	// was written, its web addresses as links.
	import { linkRuns } from '#lib/addresses.js';

	let { text }: { text: string } = $props();
</script>

{#each linkRuns(text) as run, i (i)}{#if run.href}<a
			href={run.href}
			target="_blank"
			rel="noopener noreferrer"
			class="break-words underline underline-offset-2">{run.text}</a
		>{:else}{run.text}{/if}{/each}
