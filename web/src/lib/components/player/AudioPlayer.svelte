<script lang="ts">
	// A recording played where it is shown: a round button, the picture of
	// its sound as the seek bar (a plain bar until the picture is made, and
	// for a recording too large for one), where the playback is, the loop,
	// the sound, the speed, a download and the length. The bars swell where it plays.
	// `SeekBar` moves the playback; a mouse dragged over the picture loops
	// that part, a click outside it lets the part go, and with the loop on
	// its ends are handles. Wherever the focus is in it, Space plays and
	// pauses, M turns the sound off, Left and Right skip.
	// It never starts by itself, and starting it pauses anything else the
	// page plays; the speed and the sound are the page's, so every player
	// shows the same. Nothing is fetched until it is on the screen. Why one
	// does not play is said under it, and the button then tries again. In a
	// narrow place the sound and the speed go; where there is no room for it
	// at all: `AudioButton`.
	import { onDestroy, untrack } from 'svelte';
	import { MediaQuery } from 'svelte/reactivity';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import PauseIcon from '@lucide/svelte/icons/pause';
	import PlayIcon from '@lucide/svelte/icons/play';
	import RepeatIcon from '@lucide/svelte/icons/repeat';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import { Button } from '#lib/components/ui/button/index.js';
	import {
		bars,
		clock,
		command,
		PROBLEMS,
		STEP_S,
		swell,
		type Part,
		type Problem
	} from '#lib/player/player.js';
	import { Track } from '#lib/player/track.svelte.js';
	import { cn } from '#lib/utils.js';
	import SeekBar from './SeekBar.svelte';
	import Speed from './Speed.svelte';
	import Volume from './Volume.svelte';

	let {
		src,
		name,
		id,
		bytes,
		onproblem,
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
		/** It does not play: the page may fetch a newer link for one that is
		 * `gone`, and the player goes on with it. */
		onproblem?: (problem: Problem) => void;
		class?: string;
	} = $props();

	/** Room per bar of the picture, in CSS pixels: a bar of 2 and a gap of 1. */
	const BAR = 3;
	const HEIGHT = 48;
	/** How much a bar grows under the playhead. */
	const SWELL = 0.3;
	/** Narrower than this (CSS pixels) it keeps to the essentials. */
	const NARROW = 200;
	const SMALL =
		'inline-flex h-5 min-w-5 items-center justify-center rounded px-0.5 outline-none hover:bg-muted hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 [&_svg]:size-3.5';

	const track = new Track();
	const still = new MediaQuery('(prefers-reduced-motion: reduce)');
	let root = $state<HTMLDivElement | null>(null);
	let room = $state(0);
	const narrow = $derived(room > 0 && room < NARROW);

	$effect(() => {
		const options = { key: id, bytes, name };
		const link = src;
		untrack(() => track.use(link, options));
	});
	$effect(() => {
		const problem = track.problem;
		if (problem) untrack(() => onproblem?.(problem));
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

	function onkeydown(event: KeyboardEvent) {
		if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
		if (event.target instanceof HTMLInputElement) return;
		const asked = command(event.key);
		// NOTE: Space on a button presses that button
		if (event.key === ' ' && event.target instanceof HTMLButtonElement) return;
		if (asked?.do === 'toggle') track.toggle();
		else if (asked?.do === 'mute') track.toggleMuted();
		else if (asked?.do === 'skip') track.seek(track.position + asked.by * STEP_S);
		else return;
		event.preventDefault();
		event.stopPropagation();
	}
</script>

{#snippet wave(values: number[], share: number)}
	{@const head = share * values.length}
	{@const lively = track.playing && !track.waiting && !still.current}
	{#each values as value, i (i)}
		{@const grown = lively ? 1 + SWELL * swell(i - head) : 1}
		{@const h = Math.max(2, (value * HEIGHT * grown) / (1 + SWELL))}
		<rect x={i * BAR} y={(HEIGHT - h) / 2} width={BAR - 1} height={h} rx="1" />
	{/each}
{/snippet}

{#snippet picture({ width, share, part }: { width: number; share: number; part: Part | null })}
	{@const values = bars(track.wave ?? [], Math.floor(width / BAR))}
	{@const from = part && track.duration ? (part.from / track.duration) * width : 0}
	{@const to = part && track.duration ? (part.to / track.duration) * width : width}
	<svg {width} height={HEIGHT} class="absolute inset-0 fill-muted-foreground/35" aria-hidden="true">
		{@render wave(values, share)}
	</svg>
	<svg
		{width}
		height={HEIGHT}
		class="absolute inset-0 fill-primary"
		style:clip-path="inset(0 {width - Math.max(from, Math.min(share * width, to))}px 0 {from}px)"
		aria-hidden="true"
	>
		{@render wave(values, share)}
	</svg>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (the keys of the controls in it) -->
<div
	bind:this={root}
	bind:clientWidth={room}
	class={cn('flex min-w-0 flex-col gap-1', className)}
	role="group"
	aria-label={name}
	{onkeydown}
	data-testid="audio-player"
	data-playing={track.playing}
	data-problem={track.problem ?? undefined}
	data-wave={track.wave !== null}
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
		<div class="flex min-w-0 flex-1 flex-col gap-1">
			<SeekBar
				{track}
				{name}
				parts={track.wave !== null}
				testid="audio-seek"
				class="h-12"
				children={track.wave ? picture : undefined}
			/>
			<div class="flex items-center gap-0.5 text-xs text-muted-foreground tabular-nums">
				<span class="mr-auto" data-testid="audio-at">{clock(track.position)}</span>
				<button
					type="button"
					class={cn(SMALL, track.loop && 'text-your-turn hover:text-your-turn')}
					aria-label="Loop"
					aria-pressed={track.loop}
					title={track.loop
						? 'Loop: drag its ends to loop a part'
						: track.wave
							? 'Loop; drag over the sound to loop a part'
							: 'Loop'}
					onclick={() => track.setLoop(!track.loop)}
					data-testid="audio-loop"><RepeatIcon /></button
				>
				{#if !narrow}
					<Volume {track} class={SMALL} />
					<Speed {track} testid="audio-rate" class={SMALL} />
				{/if}
				<a
					class={SMALL}
					href={src}
					download={name}
					aria-label="Download {name}"
					title="Download"
					data-testid="audio-save"><DownloadIcon /></a
				>
				<!-- NOTE: 0 is a length not known yet: a blank clock, not 0:00 -->
				<span class="ml-1" data-testid="audio-length">{clock(track.duration || NaN)}</span>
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
