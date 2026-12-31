<script lang="ts">
	// Puts what it holds into the bar above the page. A phone's bar has room
	// for a name and icons only: there it stays where it stands, but for the
	// icon that shows a side panel.
	import type { Snippet } from 'svelte';
	import { shell } from '#lib/shell.svelte.js';
	import { topbar, type Place } from '#lib/topbar.svelte.js';

	let {
		place,
		children
	}: {
		place: Place;
		children: Snippet;
	} = $props();

	const here = $derived(shell.phone && place !== 'end');
	$effect.pre(() => {
		if (!here) return topbar.put(place, children);
	});
</script>

{#if here}{@render children()}{/if}
