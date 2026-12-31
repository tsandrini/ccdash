<script lang="ts">
	// The top of a list that is loaded from its end: what came before is
	// loaded as you get near it, and what you look at stays where it is.
	// Stands before the rows, in the same parent.
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import { Button } from '#lib/components/ui/button/index.js';
	import type { Convo } from './convo.svelte.js';

	let { convo }: { convo: Convo } = $props();

	/** How far ahead of the top it loads, in heights of what shows. */
	const AHEAD = 1.5;
	/** Parts in a row that may add next to nothing here before it asks: a list
	 * that shows a little of each would load the whole session. */
	const THIN = 3;

	let el = $state<HTMLElement | null>(null);
	let thin = $state(0);
	const asks = $derived(thin >= THIN);

	function scrollerOf(node: HTMLElement): HTMLElement | null {
		for (let at = node.parentElement; at; at = at.parentElement)
			if (/auto|scroll/.test(getComputedStyle(at).overflowY)) return at;
		return null;
	}

	// The first row that shows is put back where it was.
	// NOTE: a browser does that by itself, but not at the very top, and Safari never
	$effect(() => {
		const node = el;
		if (!node) return;
		return convo.hold(() => {
			const scroller = scrollerOf(node);
			if (!scroller?.clientHeight) return () => {};
			const { top } = scroller.getBoundingClientRect();
			const tall = scroller.scrollHeight;
			const rows = [...(node.parentElement?.children ?? [])].filter(
				(row) => row !== node && row.getBoundingClientRect().bottom > top
			);
			const row = rows.find((r) => r.matches('[data-ex]')) ?? rows[0];
			const was = row?.getBoundingClientRect().top;
			return () => {
				thin = scroller.scrollHeight - tall < scroller.clientHeight / 2 ? thin + 1 : 0;
				if (row?.isConnected) scroller.scrollTop += row.getBoundingClientRect().top - was!;
			};
		});
	});

	function more() {
		thin = 0;
		void convo.load('older');
	}

	$effect(() => {
		// NOTE: watched anew after every part: one that is short leaves the top in reach
		void convo.changed.n;
		if (!el || !convo.loaded || !convo.more || convo.stuck || asks) return;
		const watch = new IntersectionObserver(
			([entry]) => {
				// NOTE: a load that failed at once is not tried for ever
				if (entry.isIntersecting && !convo.stuck) void convo.load('older');
			},
			{ root: scrollerOf(el), rootMargin: `${AHEAD * 100}% 0px 0px 0px` }
		);
		watch.observe(el);
		return () => watch.disconnect();
	});
</script>

<div bind:this={el} class={convo.more || convo.stuck ? '' : 'hidden'} data-testid="earlier">
	{#if convo.stuck}
		<p
			class="flex flex-wrap items-center justify-center gap-2 text-xs text-muted-foreground"
			role="alert"
		>
			What came before could not be loaded.
			<Button variant="outline" size="xs" onclick={more}>Try again</Button>
		</p>
	{:else if convo.more && asks}
		<p class="flex justify-center">
			<Button variant="ghost" size="xs" class="text-muted-foreground" onclick={more}
				>Look further back</Button
			>
		</p>
	{:else if convo.more}
		<p
			class="flex h-7 items-center justify-center gap-2 text-xs text-muted-foreground"
			role="status"
		>
			<LoaderCircleIcon class="size-3.5 animate-spin" /> Loading what came before…
		</p>
	{/if}
</div>
