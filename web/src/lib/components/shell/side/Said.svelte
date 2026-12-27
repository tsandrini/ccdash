<script lang="ts" module>
	/** What the list is searched for. */
	export type Find = {
		/** The words of the search, to mark; none without one. */
		words: readonly string[];
		/** The conversations it matched in, by session: the text in pieces, odd ones matched. */
		said: ReadonlyMap<string, string[] | undefined>;
	};
</script>

<script lang="ts">
	// Where a search matched in a conversation, under a title that does not
	// say it itself.
	import { folded, hasWords } from '#lib/match.js';

	let { find, id, title }: { find: Find; id: string; title: string } = $props();
	const parts = $derived(
		find.words.length && !hasWords(folded(title), find.words) ? find.said.get(id) : undefined
	);
</script>

{#if parts}
	<span class="block truncate text-xs leading-4 text-muted-foreground" data-testid="side-said"
		>{#each parts as part, i (i)}{#if i % 2}<mark class="rounded-sm bg-warning/35 text-foreground"
					>{part}</mark
				>{:else}{part}{/if}{/each}</span
	>
{/if}
