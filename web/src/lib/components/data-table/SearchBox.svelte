<script lang="ts">
	// The search box of a table or a list: what is typed takes effect a
	// moment after the last key (at once on Enter), Escape empties it, and
	// "/" pressed anywhere outside a field goes into it.
	import { untrack } from 'svelte';
	import SearchIcon from '@lucide/svelte/icons/search';
	import { MAX_Q } from '#lib/list.js';
	import { cn } from '#lib/utils.js';

	const DEBOUNCE_MS = 200;

	let {
		value = $bindable(''),
		hint = 'Search',
		onchange,
		class: className = ''
	}: {
		/** The search in effect. */
		value?: string;
		/** The placeholder, also the field's accessible name. */
		hint?: string;
		/** Called after the search in effect changed from here. */
		onchange?: (value: string) => void;
		class?: string;
	} = $props();

	let typed = $state(untrack(() => value));
	let field = $state<HTMLInputElement | null>(null);
	let timer: ReturnType<typeof setTimeout> | undefined;

	function commit(): void {
		clearTimeout(timer);
		if (value === typed) return;
		value = typed;
		onchange?.(typed);
	}

	// a search changed from outside (a reset, a link)
	$effect(() => {
		const outside = value;
		untrack(() => {
			if (outside !== typed) typed = outside;
		});
	});
</script>

<svelte:window
	onkeydown={(event) => {
		// NOTE: "/" goes to the search box, as on Sessions › Past; the first one on a page takes it
		if (event.key !== '/' || event.ctrlKey || event.metaKey || event.altKey || !field) return;
		if (event.defaultPrevented) return;
		if ((event.target as HTMLElement | null)?.closest('input, textarea, select, [contenteditable]'))
			return;
		event.preventDefault();
		field.focus();
	}}
/>

<div class={cn('relative min-w-40 flex-1 sm:max-w-xs', className)}>
	<SearchIcon
		class="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground"
	/>
	<input
		bind:this={field}
		type="search"
		class="h-8 w-full rounded-md border border-input bg-background pr-2 pl-8 text-sm outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50"
		maxlength={MAX_Q}
		placeholder={hint}
		aria-label={hint}
		value={typed}
		oninput={(event) => {
			typed = event.currentTarget.value;
			clearTimeout(timer);
			timer = setTimeout(commit, DEBOUNCE_MS);
		}}
		onkeydown={(event) => {
			if (event.key === 'Enter') commit();
			else if (event.key === 'Escape' && typed) {
				typed = '';
				commit();
			}
		}}
		data-testid="table-search"
	/>
</div>
