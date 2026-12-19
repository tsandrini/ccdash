<script lang="ts">
	// What is behind the graph, the same in 2D and 3D: a canvas under the
	// view, painted by `paintBackdrop` (which also paints a recording's
	// frames). It follows the size of its place and the theme.
	import { backdropInk, paintBackdrop } from '#lib/graph-paint.js';
	import type { GraphBackdrop } from '#lib/prefs.svelte.js';

	let { look }: { look: GraphBackdrop } = $props();

	let canvas = $state<HTMLCanvasElement | null>(null);
	let width = $state(0);
	let height = $state(0);
	/** Counts the changes of theme, so each paints again. */
	let theme = $state(0);

	$effect(() => {
		const seen = new MutationObserver(() => theme++);
		seen.observe(document.documentElement, {
			attributes: true,
			attributeFilter: ['class', 'style']
		});
		return () => seen.disconnect();
	});

	$effect(() => {
		const el = canvas;
		if (!el || !width || !height) return;
		void theme;
		const ratio = window.devicePixelRatio || 1;
		el.width = Math.round(width * ratio);
		el.height = Math.round(height * ratio);
		const ctx = el.getContext('2d');
		if (!ctx) return;
		ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
		paintBackdrop(ctx, width, height, look, backdropInk());
	});
</script>

<div
	class="pointer-events-none absolute inset-0"
	bind:clientWidth={width}
	bind:clientHeight={height}
	data-testid="graph-backdrop"
>
	<canvas bind:this={canvas} class="size-full" aria-hidden="true"></canvas>
</div>
