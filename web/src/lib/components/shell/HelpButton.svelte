<script lang="ts">
	// The help, looking like help: a round question mark in a colour no
	// area and no state has.
	import { help } from '#lib/help.svelte.js';
	import { cn } from '#lib/utils.js';

	let {
		class: className,
		onclick = () => help.show()
	}: {
		class?: string;
		/** What a click does instead of showing the help. */
		onclick?: () => void;
	} = $props();
</script>

<button
	type="button"
	aria-label="Keys and help"
	title="Keys and help (?)"
	class={cn(
		'flex size-9 shrink-0 items-center justify-center rounded-full bg-help/12 text-base font-bold text-help ring-1 ring-help/30 transition-colors outline-none ring-inset hover:bg-help hover:text-white focus-visible:ring-3 focus-visible:ring-help/50 dark:hover:text-black',
		className
	)}
	{onclick}
>
	?
</button>
