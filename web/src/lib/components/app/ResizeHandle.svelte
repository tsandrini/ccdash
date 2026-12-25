<script lang="ts">
	// The edge a column is resized at. Put into the column as its child, the
	// column being `relative` and no scroller itself, it sizes that column:
	//
	//   <aside class="relative w-60 shrink-0">
	//     <ResizeHandle name="outline" label="The outline" edge="right" min={11} keep={30} />
	//
	// Dragged, the column follows the pointer; a double click and Enter bring
	// the usual size back, the one its CSS gives it; the arrows move the edge,
	// Home and End go to the limits, Escape undoes a drag. The size is kept in
	// this browser under `name` (`sizes.svelte.ts`).
	//
	// With `cell` the column is a table's: `DataTable` sizes the cells.
	import { flushSync, untrack } from 'svelte';
	import { cubicOut } from 'svelte/easing';
	import { prefersReducedMotion } from 'svelte/motion';
	import { sizes } from '#lib/sizes.svelte.js';
	import { cssOf, dragged, limitsOf, stepped, within, type Edge } from '#lib/sizes.js';
	import { cn } from '#lib/utils.js';

	let {
		name,
		label,
		edge,
		min,
		max,
		keep,
		cell = false,
		usual,
		ongrab,
		onreset,
		class: className
	}: {
		/** What the size is kept under; one per column of the panel. */
		name: string;
		/** The column in words, for assistive technology. */
		label: string;
		/** The side of the column it is on. */
		edge: Edge;
		/** The least the column measures, in rem. */
		min: number;
		/** The most, in rem. */
		max?: number;
		/** What the rest of the row keeps, in rem. */
		keep?: number;
		cell?: boolean;
		/** The usual size in pixels, where taking the kept one away does not show it. */
		usual?: () => number;
		/** Before the size first changes; what it returns undoes it, when the drag is undone. */
		ongrab?: () => (() => void) | void;
		/** Once the usual size is back. */
		onreset?: () => void;
		/** Its place, where a gap between the columns moves their middle. */
		class?: string;
	} = $props();

	const GLIDE_MS = 180;
	/** What a hand moves without meaning to, in pixels. */
	const SLACK = 3;

	let handle = $state<HTMLElement>();
	let drag = $state.raw<{ x: number; y: number; size: number; was: number | undefined }>();
	let moved = $state(false);
	let now = $state(0);
	let frame = 0;
	/** Where a glide leads: the size in pixels, for the next key to go on
	 * from, and what is kept there (undefined: the usual size). */
	let goal: { size: number; kept: number | undefined } | undefined;
	let ungrab: (() => void) | void;

	const upright = $derived(edge !== 'top');
	const bounds = $derived({ min, max, keep });

	const rem = () => parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
	function measured(): number {
		const box = handle?.parentElement?.getBoundingClientRect();
		return (upright ? box?.width : box?.height) ?? 0;
	}
	function limits() {
		const row = handle?.parentElement?.parentElement;
		return limitsOf(bounds, (upright ? row?.clientWidth : row?.clientHeight) ?? 0, rem());
	}

	$effect(() => {
		const column = handle?.parentElement;
		const size = sizes.of(name);
		if (!column || cell || size === undefined) return;
		const [side, most] = upright ? ['width', 'max-width'] : ['height', 'max-height'];
		column.style.setProperty(side, cssOf(size, bounds));
		column.style.setProperty(most, 'none');
		return () => {
			column.style.removeProperty(side);
			column.style.removeProperty(most);
		};
	});

	$effect(() => {
		const column = handle?.parentElement;
		if (!column || cell) return;
		const observer = new ResizeObserver(() => (now = measured()));
		observer.observe(column);
		return () => observer.disconnect();
	});

	// NOTE: gone in the middle of a move (the pane closed): it is kept where it
	// was led. Never otherwise: another tab may have kept a newer size
	$effect(() => () => {
		cancelAnimationFrame(frame);
		untrack(() => {
			if (goal) sizes.show(name, goal.kept);
			if (goal || (drag && moved)) sizes.keep(name);
		});
	});

	function show(size: number) {
		sizes.show(name, size / rem());
	}

	/** Moves the column to a size in pixels, keeps it as `kept` there, and says so. */
	function glide(to: number, kept: number | undefined, done?: () => void) {
		cancelAnimationFrame(frame);
		const from = measured();
		goal = { size: to, kept };
		const arrive = () => {
			goal = undefined;
			sizes.show(name, kept);
			sizes.keep(name);
			done?.();
		};
		if (prefersReducedMotion.current || Math.abs(to - from) < 1) return arrive();
		const start = performance.now();
		const tick = (at: number) => {
			const part = Math.min(1, Math.max(0, (at - start) / GLIDE_MS));
			show(from + (to - from) * cubicOut(part));
			if (part < 1) frame = requestAnimationFrame(tick);
			else arrive();
		};
		// NOTE: at once, before the page paints: the usual size was just measured in it
		show(from);
		frame = requestAnimationFrame(tick);
	}

	function reset() {
		if (sizes.of(name) === undefined) return;
		cancelAnimationFrame(frame);
		const from = sizes.of(name);
		let to = usual?.();
		if (to === undefined) {
			flushSync(() => sizes.show(name, undefined));
			to = measured();
			flushSync(() => sizes.show(name, from));
		}
		glide(to, usual && to / rem(), onreset);
	}

	function onpointerdown(event: PointerEvent) {
		if (event.button !== 0) return;
		event.stopPropagation();
		handle?.setPointerCapture(event.pointerId);
		moved = false;
		drag = { x: event.clientX, y: event.clientY, size: measured(), was: sizes.of(name) };
	}

	function onpointermove(event: PointerEvent) {
		if (!drag) return;
		const [x, y] = [event.clientX - drag.x, event.clientY - drag.y];
		if (!moved) {
			if (Math.abs(upright ? x : y) < SLACK) return;
			moved = true;
			if (goal) {
				// NOTE: taken out of a glide: on from where it is
				cancelAnimationFrame(frame);
				drag = { x: event.clientX, y: event.clientY, size: measured(), was: goal.kept };
				goal = undefined;
				return;
			}
			ungrab = ongrab?.();
		}
		show(within(dragged(drag.size, edge, x, y), limits()));
	}

	/** Ends a drag: where it is, or back where it was. */
	function drop(back = false) {
		if (!drag) return;
		if (back && moved) {
			sizes.show(name, drag.was);
			ungrab?.();
		}
		if (moved) sizes.keep(name);
		drag = undefined;
		ungrab = undefined;
	}

	function onkeydown(event: KeyboardEvent) {
		if (event.altKey || event.ctrlKey || event.metaKey) return;
		if (event.key === 'Escape') {
			if (!drag) return;
			drop(true);
		} else if (event.key === 'Enter') reset();
		else {
			const size = goal?.size ?? measured();
			const to = stepped(event.key, event.shiftKey, size, edge, limits(), rem());
			if (to === undefined) return;
			ongrab?.();
			glide(to, to / rem());
		}
		event.preventDefault();
		event.stopPropagation();
	}

	const range = $derived.by(() => {
		void now;
		return handle && !cell ? limits() : { min: 0, max: 0 };
	});
	const aria = $derived(
		cell
			? { 'aria-hidden': true as const, tabindex: -1 }
			: {
					'aria-label': `${label}: its size`,
					'aria-orientation': upright ? ('vertical' as const) : ('horizontal' as const),
					'aria-valuenow': Math.round(now),
					'aria-valuemin': Math.round(range.min),
					'aria-valuemax': Number.isFinite(range.max) ? Math.round(range.max) : undefined,
					'aria-valuetext': `${Math.round(now)} pixels`,
					tabindex: 0
				}
	);
</script>

<div
	bind:this={handle}
	role="separator"
	{...aria}
	title="Drag to resize, double-click for the usual size"
	class={cn(
		'group/handle absolute z-20 flex touch-none items-center justify-center outline-none select-none',
		upright
			? 'inset-y-0 w-2.5 cursor-col-resize pointer-coarse:w-6'
			: 'inset-x-0 -top-1.25 h-2.5 cursor-row-resize pointer-coarse:-top-3 pointer-coarse:h-6',
		cell
			? 'right-0 w-2 justify-end pointer-coarse:w-4'
			: edge === 'right'
				? '-right-1.25 pointer-coarse:-right-3'
				: edge === 'left' && '-left-1.25 pointer-coarse:-left-3',
		className
	)}
	data-testid="resize"
	data-column={name}
	data-moving={moved && drag ? '' : undefined}
	{onpointerdown}
	{onpointermove}
	onpointerup={() => drop()}
	onpointercancel={() => drop(true)}
	onlostpointercapture={() => drop()}
	ondblclick={(event) => {
		event.stopPropagation();
		reset();
	}}
	{onkeydown}
>
	<span
		class={cn(
			'rounded-full bg-ring opacity-0 transition-opacity duration-150 group-hover/handle:opacity-100 group-hover/handle:delay-100 group-focus-visible/handle:opacity-100 group-data-moving/handle:opacity-100 group-data-moving/handle:delay-0',
			upright ? 'h-full w-0.75' : 'h-0.75 w-full'
		)}
	></span>
	{#if !cell}
		<!-- NOTE: a finger has no hover to find the edge by -->
		<span
			class={cn(
				'absolute hidden rounded-full bg-foreground/25 pointer-coarse:block',
				upright ? 'h-10 w-1' : 'h-1 w-10'
			)}
		></span>
	{/if}
</div>
