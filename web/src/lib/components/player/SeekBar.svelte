<script lang="ts">
	// Where a file's playback is, and the way to move it: a click, a tap or
	// a sideways drag, and once it has the focus the arrows, Page Up and
	// Down, Home and End. The time under the pointer shows above it. While
	// the file loops, its two ends are handles that narrow the loop to a
	// part; with `parts` a mouse dragged over the bar picks one at once.
	// What is drawn in it is the player's (`children`), else a plain bar
	// with what of the file is here.
	import type { Snippet } from 'svelte';
	import { clock, fraction, moveBy, moveEnd, partOf, type Part } from '#lib/player/player.js';
	import type { Track } from '#lib/player/track.svelte.js';
	import { cn } from '#lib/utils.js';

	let {
		track,
		name,
		parts = false,
		live = false,
		dark = false,
		onscrub,
		testid,
		class: className,
		children
	}: {
		track: Track;
		/** The file's name, for the labels. */
		name: string;
		/** A mouse dragged over it picks the part to loop, not the place. */
		parts?: boolean;
		/** The playback follows a drag, for a video to show where it is. */
		live?: boolean;
		/** It lies over a picture: white on dark, whatever the theme. */
		dark?: boolean;
		/** A drag along it starts, or is over. */
		onscrub?: (on: boolean) => void;
		testid: string;
		/** Its height. */
		class?: string;
		/** Draws the file: its width in pixels, and where the playback shows
		 * (0 to 1; a drag's place while one is on). */
		children?: Snippet<[{ width: number; share: number; part: Part | null }]>;
	} = $props();

	/** A mouse that moved less than this (CSS pixels) clicked. */
	const DRAG_PX = 4;

	let bar = $state<HTMLDivElement | null>(null);
	let width = $state(0);
	/** Where a drag along the bar is, in seconds, until it lets go. */
	let scrub = $state<number | null>(null);
	/** The part a mouse is picking. */
	let picking = $state<Part | null>(null);
	/** Where the mouse is over it, in seconds. */
	let hover = $state<number | null>(null);
	/** The pointer that drags; a second finger is not followed. */
	let drag: { id: number; x: number; at: number; picks: boolean } | null = null;

	const length = $derived(track.duration);
	const at = $derived(scrub ?? track.position);
	const of = (seconds: number) => (length > 0 ? Math.min(1, Math.max(0, seconds / length)) : 0);
	const share = $derived(of(at));
	const part = $derived(picking ?? track.part);
	const ends = $derived(track.part ?? { from: 0, to: length });
	const total = $derived(clock(length || NaN));
	const told = $derived(picking ? null : (scrub ?? hover));

	function place(event: PointerEvent): number {
		const box = bar?.getBoundingClientRect();
		return box ? fraction(event.clientX, box.left, box.width) * length : 0;
	}

	function move(event: PointerEvent) {
		if (event.pointerType === 'mouse') hover = length ? place(event) : null;
		if (event.pointerId !== drag?.id) return;
		const to = place(event);
		if (drag.picks && (picking || Math.abs(event.clientX - drag.x) > DRAG_PX)) {
			scrub = null;
			picking = partOf(drag.at, to, length);
			return;
		}
		scrub = to;
		// NOTE: one seek at a time: a video asked faster than it decodes shows nothing
		if (live && !track.seeking) track.seek(to);
	}

	function letGo(event: PointerEvent, taken: boolean) {
		if (event.pointerId !== drag?.id) return;
		drag = null;
		onscrub?.(false);
		if (taken && picking) track.setPart(picking);
		else if (taken && scrub !== null) track.seek(scrub);
		scrub = picking = null;
	}

	/** An end of the loop, moved to where the pointer or the key says. */
	function moveTo(end: 'from' | 'to', to: number) {
		track.setPart(moveEnd(ends, end, to, length));
	}
</script>

{#snippet handle(end: 'from' | 'to')}
	<div
		class={cn(
			'group/end absolute inset-y-0 z-10 flex w-4 -translate-x-1/2 cursor-ew-resize touch-none justify-center outline-none',
			dark && '-inset-y-1'
		)}
		style:left="{of(ends[end]) * 100}%"
		role="slider"
		tabindex="0"
		aria-label="{end === 'from' ? 'Start' : 'End'} of the loop in {name}"
		aria-valuemin={0}
		aria-valuemax={Math.round(length)}
		aria-valuenow={Math.round(ends[end])}
		aria-valuetext={clock(ends[end])}
		title="Drag to loop a part"
		onpointerdown={(event) => {
			if (event.button === 0) event.currentTarget.setPointerCapture(event.pointerId);
		}}
		onpointermove={(event) => {
			if (event.currentTarget.hasPointerCapture(event.pointerId)) moveTo(end, place(event));
		}}
		onkeydown={(event) => {
			if (event.altKey || event.ctrlKey || event.metaKey) return;
			const to = moveBy(event.key, ends[end], length);
			if (to === null) return;
			event.preventDefault();
			moveTo(end, to);
		}}
		data-testid="{testid}-{end}"
	>
		<span
			class={cn(
				'h-full w-1 rounded-full bg-your-turn ring-ring/60 group-hover/end:w-1.5 group-focus-visible/end:ring-3',
				dark && 'ring-white/60'
			)}
		></span>
	</div>
{/snippet}

<div class={cn('relative select-none', className)} bind:clientWidth={width}>
	<div
		bind:this={bar}
		class={cn(
			'group/bar absolute inset-0 cursor-pointer touch-pan-y rounded-sm outline-none focus-visible:ring-3 focus-visible:ring-ring/50 aria-disabled:cursor-default',
			dark && 'focus-visible:ring-white/60'
		)}
		role="slider"
		tabindex={length ? 0 : -1}
		aria-label="Where in {name}"
		aria-disabled={!length}
		aria-valuemin={0}
		aria-valuemax={Math.round(length)}
		aria-valuenow={Math.round(at)}
		aria-valuetext="{clock(at)} of {total}"
		onpointerdown={(event) => {
			if (!length || event.button !== 0 || drag) return;
			const from = place(event);
			drag = {
				id: event.pointerId,
				x: event.clientX,
				at: from,
				picks: parts && event.pointerType === 'mouse'
			};
			scrub = from;
			onscrub?.(true);
			event.currentTarget.setPointerCapture(event.pointerId);
		}}
		onpointermove={move}
		onpointerup={(event) => letGo(event, true)}
		onpointercancel={(event) => letGo(event, false)}
		onlostpointercapture={(event) => letGo(event, false)}
		onpointerleave={() => (hover = null)}
		onkeydown={(event) => {
			if (event.altKey || event.ctrlKey || event.metaKey) return;
			const to = moveBy(event.key, track.position, length);
			if (to === null) return;
			event.preventDefault();
			track.seek(to);
		}}
		data-testid={testid}
	>
		{#if part}
			<div
				class="absolute inset-y-0 rounded-sm bg-your-turn/15"
				style:left="{of(part.from) * 100}%"
				style:width="{(of(part.to) - of(part.from)) * 100}%"
				data-testid="{testid}-part"
			></div>
		{/if}
		{#if children}
			{@render children({ width, share, part })}
		{:else}
			{@const fill = dark ? 'bg-white' : 'bg-primary'}
			<div
				class={cn(
					'absolute inset-x-0 top-1/2 h-1 -translate-y-1/2 overflow-hidden rounded-full transition-[height] group-hover/bar:h-1.5',
					dark ? 'bg-white/25' : 'bg-muted-foreground/20'
				)}
			>
				{#each track.buffered as have (have.from)}
					<div
						class={cn('absolute inset-y-0', dark ? 'bg-white/30' : 'bg-muted-foreground/25')}
						style:left="{of(have.from) * 100}%"
						style:width="{(of(have.to) - of(have.from)) * 100}%"
					></div>
				{/each}
				<div class={cn('relative h-full', fill)} style:width="{share * 100}%"></div>
			</div>
			{#if length}
				<div
					class={cn(
						'absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full shadow-sm',
						fill
					)}
					style:left="{share * 100}%"
				></div>
			{/if}
		{/if}
		{#if told !== null && children}
			<div
				class="absolute inset-y-0 w-px bg-foreground/50"
				style:left="{of(told) * 100}%"
				aria-hidden="true"
			></div>
		{/if}
	</div>
	{#if track.loop && length && !picking}
		{@render handle('from')}
		{@render handle('to')}
	{/if}
	{#if picking || told !== null}
		<!-- NOTE: held within the bar: a tile cuts what sticks out of it -->
		<div
			class="pointer-events-none absolute bottom-full z-20 mb-1 -translate-x-1/2 rounded bg-black/80 px-1.5 py-0.5 text-xs whitespace-nowrap text-white tabular-nums"
			style:left="clamp(1.5rem, {of(told ?? picking?.to ?? 0) * 100}%, calc(100% - 1.5rem))"
			data-testid="{testid}-time"
			aria-hidden="true"
		>
			{picking ? `${clock(picking.from)} – ${clock(picking.to)}` : clock(told ?? 0)}
		</div>
	{/if}
</div>
