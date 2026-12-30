<script lang="ts">
	// A picture of the lightbox in a frame that fills its stage: whole and
	// never larger than it is, until it is zoomed into. Two fingers, a
	// double tap (or click) and the wheel zoom where they are, `+`, `-` and
	// `0` in the middle; zoomed in, a finger or the mouse moves it. The
	// whole frame takes them: beside a flat picture on a phone there is more
	// room for fingers than on it.
	import { untrack } from 'svelte';
	import {
		closer,
		FIT,
		held,
		isDouble,
		largest,
		NEARLY_FIT,
		pinch,
		TAP_PX,
		wheelBy,
		zoomAt,
		type Point,
		type Tap,
		type View
	} from '#lib/zoom.js';

	let {
		src,
		name,
		shown,
		onbeside,
		onerror
	}: {
		src: string;
		/** The alternative text. */
		name: string;
		/** Whether it is the open file; one that is not is only loaded, and is whole when it opens. */
		shown: boolean;
		/** A click beside the picture while all of it shows. */
		onbeside: () => void;
		/** It did not load. */
		onerror: () => void;
	} = $props();

	const MIDDLE: Point = { x: 0, y: 0 };
	/** A press of `+` or `-`. */
	const KEY_STEP = 1.5;

	let frame = $state<HTMLElement>();
	const room = $state({ width: 0, height: 0 });
	const fitted = $state({ width: 0, height: 0 });
	const natural = $state({ width: 0, height: 0 });

	let asked = $state.raw<View>(FIT);
	// NOTE: held here and not where it is set, so that a phone turned round keeps it in its frame
	const view = $derived(held(asked, fitted, room));
	const most = $derived(largest(fitted, natural));
	/** Whether the last change goes there smoothly: a jump does, what follows a hand does not. */
	let eased = $state(false);

	/** The fingers (or the mouse's button) that are down, by pointer. */
	let down: Record<number, Point> = {};
	/** Where the first of them went down, and whether that was beside the picture. */
	let start = { ...MIDDLE, beside: false };
	/** Whether they have done more than tap. */
	let moved = false;
	let tapped: Tap | null = null;

	$effect.pre(() => {
		if (shown) return;
		untrack(() => {
			asked = FIT;
			eased = false;
			down = {};
			tapped = null;
		});
	});

	function set(to: View, smoothly: boolean) {
		eased = smoothly;
		asked = to;
	}

	/** Whether less than the whole picture may show: a finger then moves it. */
	export function zoomed(): boolean {
		return view.scale > 1;
	}

	/**
	 * Zooms in, or back to the whole picture.
	 *
	 * @param at - What stays in its place, from the middle of the frame.
	 */
	export function toggle(at: Point = MIDDLE) {
		set(zoomed() ? FIT : zoomAt(view, closer(fitted, natural), at, most), true);
	}

	/**
	 * A key for the picture, from the page around it.
	 *
	 * @param event - The key; taken from the page when it zooms.
	 */
	export function key(event: KeyboardEvent) {
		// NOTE: with Ctrl or Cmd they zoom the page; Shift is how some keyboards type them
		if (event.altKey || event.ctrlKey || event.metaKey) return;
		if (event.key === '+' || event.key === '=')
			set(zoomAt(view, view.scale * KEY_STEP, MIDDLE, most), true);
		else if (event.key === '-') set(zoomAt(view, view.scale / KEY_STEP, MIDDLE, most), true);
		else if (event.key === '0') set(FIT, true);
		else return;
		event.preventDefault();
	}

	/** Where an event is, from the middle of the frame. */
	function place(event: MouseEvent): Point {
		const box = frame!.getBoundingClientRect();
		return {
			x: event.clientX - box.left - box.width / 2,
			y: event.clientY - box.top - box.height / 2
		};
	}

	function onpointerdown(event: PointerEvent) {
		if (event.button !== 0) return;
		const at = place(event);
		if (Object.keys(down).length) moved = true;
		else {
			moved = false;
			start = { ...at, beside: event.target === event.currentTarget };
		}
		down[event.pointerId] = at;
		// NOTE: a mouse let go of outside is still heard, and its click is the frame's, not the page's
		frame!.setPointerCapture(event.pointerId);
	}

	function onpointermove(event: PointerEvent) {
		const from = down[event.pointerId];
		if (!from) return;
		const to = place(event);
		moved ||= Math.hypot(to.x - start.x, to.y - start.y) > TAP_PX;
		const other = Object.entries(down).find(([id]) => Number(id) !== event.pointerId)?.[1];
		if (other) set(pinch(view, [from, other], [to, other], most), false);
		else if (moved && zoomed())
			set({ ...view, x: view.x + to.x - from.x, y: view.y + to.y - from.y }, false);
		down[event.pointerId] = to;
	}

	function onpointerup(event: PointerEvent) {
		if (!(event.pointerId in down)) return;
		delete down[event.pointerId];
		if (Object.keys(down).length) return;
		if (moved) {
			tapped = null;
			if (zoomed() && view.scale < NEARLY_FIT) set(FIT, true);
			return;
		}
		const tap = { ...place(event), at: event.timeStamp };
		if (isDouble(tapped, tap)) {
			tapped = null;
			toggle(tap);
		} else tapped = tap;
	}

	function onpointercancel(event: PointerEvent) {
		moved = true;
		onpointerup(event);
	}

	function onwheel(event: WheelEvent) {
		// NOTE: a trackpad's pinch would zoom the page
		event.preventDefault();
		set(zoomAt(view, view.scale * wheelBy(event), place(event), most), false);
	}
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions (the lightbox has the keys: Escape, and those of `key`) -->
<div
	bind:this={frame}
	bind:clientWidth={room.width}
	bind:clientHeight={room.height}
	class={[
		'flex size-full touch-none items-center justify-center overflow-hidden select-none',
		!shown && 'hidden',
		zoomed() && 'cursor-grab active:cursor-grabbing'
	]}
	data-pans={zoomed() || undefined}
	{onpointerdown}
	{onpointermove}
	{onpointerup}
	{onpointercancel}
	{onwheel}
	onclick={(event) => {
		// NOTE: the second of a double click that opened it is none of its own
		if (event.detail < 2 && start.beside && !moved && !zoomed()) onbeside();
	}}
>
	<img
		bind:clientWidth={fitted.width}
		bind:clientHeight={fitted.height}
		bind:naturalWidth={natural.width}
		bind:naturalHeight={natural.height}
		{src}
		alt={shown ? name : ''}
		draggable="false"
		class={[
			'max-h-full max-w-full bg-white object-contain',
			eased && 'transition-transform duration-200 motion-reduce:transition-none'
		]}
		style:transform="translate({view.x}px, {view.y}px) scale({view.scale})"
		data-testid={shown ? 'lightbox-image' : undefined}
		{onerror}
	/>
</div>
