<script lang="ts">
	// A text with the words of a search marked in it, as every table and
	// list of the panel marks them. Text nodes and <mark>, never markup from
	// the text itself.
	import { highlightParts } from '#lib/match.js';

	let { text, words }: { text: string; words: readonly string[] } = $props();

	const parts = $derived(highlightParts(text, words));
</script>

{#each parts as part, index (index)}{#if part.hit}<mark
			class="rounded-sm bg-warning/35 text-foreground">{part.text}</mark
		>{:else}{part.text}{/if}{/each}
