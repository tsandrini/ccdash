<!-- Ported from the author's own ACL module. -->
<script lang="ts">
	// A permission's code as a chip, the words of a search marked in it.
	import Highlight from '#lib/components/app/Highlight.svelte';
	import { cn } from '#lib/utils.js';

	let {
		code,
		words = [],
		class: className
	}: {
		/** The code, or the part of it a row shows. */
		code: string;
		/** The search's words (`searchWords`); none marks nothing. */
		words?: readonly string[];
		class?: string;
	} = $props();
</script>

<code
	class={cn(
		'inline-block rounded-md bg-muted px-1.5 py-0.5 font-mono text-xs font-medium text-foreground',
		className
	)}><Highlight text={code} {words} /></code
>
