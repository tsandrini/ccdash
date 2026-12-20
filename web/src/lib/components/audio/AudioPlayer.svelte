<script lang="ts">
	// A recording played where it is shown: a round button, the picture of
	// its sound as the seek bar (a plain bar until the picture is made, and
	// for a recording too large for one), where the playback is, the speed
	// and the length. A click or a drag along the bar moves the playback,
	// as do the arrows, Page Up and Down, Home and End once it has the focus.
	// It never starts by itself, and starting it pauses any other recording
	// of the page; the speed is the page's, so every player shows the same.
	// Nothing is fetched until it is on the screen. Why one does not play is
	// said under it, and the button then tries again. Where there is no
	// room for it: `AudioButton`.
	import { onDestroy, untrack } from 'svelte';
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import PauseIcon from '@lucide/svelte/icons/pause';
	import PlayIcon from '@lucide/svelte/icons/play';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import { bars, clock, fraction, moveBy, nextRate, PROBLEMS } from '#lib/audio/player.js';
	import { Track } from '#lib/audio/track.svelte.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { cn } from '#lib/utils.js';

	let {
		src,
		name,
		id,
		bytes,
		class: className
	}: {
		/** Where the recording is: a link the browser may fetch (an attachment's `url`). */
		src: string;
		/** Its name: the controls' labels, and the lock screen's while it plays. */
		name: string;
		/** What tells it from other recordings (an attachment's id): a new
		 * link with the same id keeps the playback, and its picture is made
		 * once a page. Default: the link. */
		id?: string;
		/** Its size in bytes: only a small recording's picture is made, and
		 * none without a size. */
		bytes?: number;
		class?: string;
	} = $props();

	/** Room per bar of the picture, in CSS pixels: a bar of 2 and a gap of 1. */
	const BAR = 3;
	const HEIGHT = 36;

	const track = new Track();
	let root = $state<HTMLDivElement | null>(null);
	let seekbar = $state<HTMLDivElement | null>(null);
	let width = $state(0);
	/** Where a drag along the bar is, in seconds, until it lets go. */
	let scrub = $state<number | null>(null);
	/** The pointer that drags; a second finger is not followed. */
	let dragging: number | null = null;

	const length = $derived(track.duration);
	const at = $derived(scrub ?? track.position);
	const share = $derived(length > 0 ? Math.min(1, Math.max(0, at / length)) : 0);
	const shown = $derived(track.wave && width ? bars(track.wave, Math.floor(width / BAR)) : null);
	/** NOTE: 0 is a length not known yet: a blank clock, not 0:00 */
	const total = $derived(clock(length || NaN));

	$effect(() => {
		const options = { key: id, bytes, name };
		const link = src;
		untrack(() => track.use(link, options));
	});
	onDestroy(() => track.destroy());

	// the length and the picture once the player is on the screen, not for a page of them at once
	$effect(() => {
		const element = root;
		if (!element) return;
		const seen = new IntersectionObserver((entries) => {
			if (!entries.some((e) => e.isIntersecting)) return;
			seen.disconnect();
			track.want();
		});
		seen.observe(element);
		return () => seen.disconnect();
	});

	function place(event: PointerEvent): number {
		const box = seekbar?.getBoundingClientRect();
		return box ? fraction(event.clientX, box.left, box.width) * length : 0;
	}

	function letGo(event: PointerEvent, seek: boolean) {
		if (event.pointerId !== dragging) return;
		dragging = null;
		if (seek && scrub !== null) track.seek(scrub);
		scrub = null;
	}
</script>

{#snippet picture(values: number[])}
	{#each values as value, i (i)}
		{@const h = Math.max(2, value * HEIGHT)}
		<rect x={i * BAR} y={(HEIGHT - h) / 2} width={BAR - 1} height={h} rx="1" />
	{/each}
{/snippet}

<div
	bind:this={root}
	class={cn('flex min-w-0 flex-col gap-1', className)}
	data-testid="audio-player"
	data-playing={track.playing}
	data-problem={track.problem ?? undefined}
	data-wave={shown !== null}
>
	<div class="flex min-w-0 items-center gap-2.5">
		<Button
			size="icon-lg"
			class="rounded-full"
			aria-label="{track.problem ? 'Try again to play' : track.playing ? 'Pause' : 'Play'} {name}"
			title={track.problem ? 'Try again' : track.playing ? 'Pause' : 'Play'}
			onclick={() => track.toggle()}
			data-testid="audio-toggle"
		>
			{#if track.problem}
				<RotateCcwIcon />
			{:else if track.playing && track.waiting}
				<LoaderCircleIcon class="animate-spin" />
			{:else if track.playing}
				<PauseIcon class="fill-current" />
			{:else}
				<PlayIcon class="fill-current" />
			{/if}
		</Button>
		<div class="flex min-w-0 flex-1 flex-col gap-0.5">
			<div
				bind:this={seekbar}
				bind:clientWidth={width}
				class="relative cursor-pointer touch-pan-y rounded-sm outline-none select-none focus-visible:ring-3 focus-visible:ring-ring/50 aria-disabled:cursor-default"
				style:height="{HEIGHT}px"
				role="slider"
				tabindex={length ? 0 : -1}
				aria-label="Where in {name}"
				aria-disabled={!length}
				aria-valuemin={0}
				aria-valuemax={Math.round(length)}
				aria-valuenow={Math.round(at)}
				aria-valuetext="{clock(at)} of {total}"
				onpointerdown={(event) => {
					if (!length || event.button !== 0 || dragging !== null) return;
					dragging = event.pointerId;
					scrub = place(event);
					event.currentTarget.setPointerCapture(event.pointerId);
				}}
				onpointermove={(event) => {
					if (event.pointerId === dragging) scrub = place(event);
				}}
				onpointerup={(event) => letGo(event, true)}
				onpointercancel={(event) => letGo(event, false)}
				onlostpointercapture={(event) => letGo(event, false)}
				onkeydown={(event) => {
					if (event.altKey || event.ctrlKey || event.metaKey) return;
					const to = moveBy(event.key, track.position, length);
					if (to === null) return;
					event.preventDefault();
					track.seek(to);
				}}
				data-testid="audio-seek"
			>
				{#if shown}
					<svg
						{width}
						height={HEIGHT}
						class="absolute inset-0 fill-muted-foreground/35"
						aria-hidden="true">{@render picture(shown)}</svg
					>
					<div class="absolute inset-y-0 left-0 overflow-hidden" style:width="{share * width}px">
						<svg {width} height={HEIGHT} class="fill-primary" aria-hidden="true"
							>{@render picture(shown)}</svg
						>
					</div>
				{:else}
					<div
						class="absolute inset-x-0 top-1/2 h-1 -translate-y-1/2 overflow-hidden rounded-full bg-muted-foreground/20"
					>
						<div class="h-full bg-primary" style:width="{share * 100}%"></div>
					</div>
					{#if length}
						<div
							class="absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-primary shadow-sm"
							style:left="{share * 100}%"
						></div>
					{/if}
				{/if}
			</div>
			<div class="flex items-center gap-1 text-xs text-muted-foreground tabular-nums">
				<span data-testid="audio-at">{clock(at)}</span>
				<button
					type="button"
					class="ml-auto rounded px-1 outline-none hover:bg-muted hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50"
					aria-label="Speed {track.rate}×: change it"
					title="Speed"
					onclick={() => track.setRate(nextRate(track.rate))}
					data-testid="audio-rate">{track.rate}×</button
				>
				<span data-testid="audio-length">{total}</span>
			</div>
		</div>
	</div>
	{#if track.problem}
		<p class="text-xs text-critical" role="alert" data-testid="audio-problem">
			{PROBLEMS[track.problem]}
			{#if track.problem === 'unplayable'}
				<a class="underline" href={src} download={name} data-testid="audio-download">Download it</a>
			{/if}
		</p>
	{/if}
</div>
