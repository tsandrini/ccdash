<script lang="ts">
	// A video played where it is shown, with the panel's own controls over
	// it: play, where it is, the speed, the sound, the loop, a window of its
	// own (picture in picture), a download and the whole screen. They fade
	// while it plays and come back with the mouse, a tap or a key. A click
	// on the picture plays and pauses, a double click fills the screen; a
	// tap shows and hides the controls. Paused, it goes frame by frame, and
	// where the page takes it (`onstill`) the frame goes into the message
	// being written: Claude cannot watch a video, but it sees a picture.
	// Wherever the focus is in it: Space, M, F, `,` and `.`, Left and Right
	// (`command`); a page that shows it large hands its own keys to `key`.
	// It never starts by itself unless told to, and starting it pauses
	// anything else the page plays. Nothing is fetched until it is on the
	// screen. Why one does not play is said over it.
	//
	// Its size: as high as `--h` (set it with `class`, `h-96` by default)
	// and as wide as the picture makes it, never wider than its place; a
	// class that sets a width replaces that, and `--ratio` is the picture's.
	import { onDestroy, untrack } from 'svelte';
	import CheckIcon from '@lucide/svelte/icons/check';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import EllipsisVerticalIcon from '@lucide/svelte/icons/ellipsis-vertical';
	import ImagePlusIcon from '@lucide/svelte/icons/image-plus';
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import MaximizeIcon from '@lucide/svelte/icons/maximize';
	import MinimizeIcon from '@lucide/svelte/icons/minimize';
	import PauseIcon from '@lucide/svelte/icons/pause';
	import PictureInPicture2Icon from '@lucide/svelte/icons/picture-in-picture-2';
	import PlayIcon from '@lucide/svelte/icons/play';
	import RepeatIcon from '@lucide/svelte/icons/repeat';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import StepBackIcon from '@lucide/svelte/icons/step-back';
	import StepForwardIcon from '@lucide/svelte/icons/step-forward';
	import * as Menu from '#lib/components/ui/dropdown-menu/index.js';
	import {
		clock,
		command,
		FRAME_S,
		PROBLEMS,
		RATES,
		STEP_S,
		type Problem
	} from '#lib/player/player.js';
	import { stillOf } from '#lib/player/still.js';
	import { Track } from '#lib/player/track.svelte.js';
	import type { TakeFile } from '#lib/prompt-files.svelte.js';
	import { cn } from '#lib/utils.js';
	import SeekBar from './SeekBar.svelte';
	import Speed from './Speed.svelte';
	import Volume from './Volume.svelte';

	let {
		src,
		name,
		id,
		autoplay = false,
		arrows = true,
		onstill = null,
		onproblem,
		testid = 'video-player',
		class: className
	}: {
		/** Where the video is: a link the browser may fetch (an attachment's `url`). */
		src: string;
		/** Its name: the controls' labels, the lock screen's while it plays,
		 * what it is downloaded as. */
		name: string;
		/** What tells it from other files (an attachment's id): a new link
		 * with the same id keeps the playback. Default: the link. */
		id?: string;
		/** It plays as soon as it is there. */
		autoplay?: boolean;
		/** Left and Right skip; off where they are the page's (they still
		 * skip on the whole screen, and on the seek bar). */
		arrows?: boolean;
		/** Takes a still into the message being written; none: no such button. */
		onstill?: TakeFile | null;
		/** It does not play: the page may fetch a newer link for one that is
		 * `gone`, and the player goes on with it. */
		onproblem?: (problem: Problem) => void;
		testid?: string;
		class?: string;
	} = $props();

	/** The controls fade this long after the last move while it plays. */
	const IDLE_MS = 2500;
	const SAID_MS = 2500;
	/** Narrower than this (CSS pixels) the speed goes into the menu. */
	const NARROW = 320;
	/** Times between frames outside these are a jump, not the video's rate. */
	const FRAME_RANGE_S = [1 / 250, 1 / 5] as const;
	const CONTROL =
		'inline-flex h-8 min-w-8 shrink-0 items-center justify-center rounded-md text-sm text-white tabular-nums outline-none hover:bg-white/20 focus-visible:ring-3 focus-visible:ring-white/60 disabled:opacity-40 [&_svg]:size-4.5';
	const BIG =
		'pointer-events-auto inline-flex items-center justify-center rounded-full bg-black/60 text-white outline-none hover:bg-black/80 focus-visible:ring-3 focus-visible:ring-white/60';

	const track = new Track('video');
	let root = $state<HTMLDivElement | null>(null);
	let video = $state<HTMLVideoElement | null>(null);
	let room = $state(0);
	let ratio = $state(16 / 9);
	/** A frame is there to take. */
	let ready = $state(false);
	let started = $state(false);
	let idle = $state(true);
	let menu = $state(false);
	let speeds = $state(false);
	let scrubbing = $state(false);
	let full = $state(false);
	/** What came of taking a still, for a moment. */
	let said = $state<{ text: string; good: boolean } | null>(null);
	let taking = $state(false);
	let frame = FRAME_S;
	let touched = false;
	let idling: ReturnType<typeof setTimeout> | undefined;
	let saying: ReturnType<typeof setTimeout> | undefined;

	const narrow = $derived(room > 0 && room < NARROW);
	const shown = $derived(!track.playing || !idle || menu || speeds || scrubbing);
	const canPip = typeof document !== 'undefined' && document.pictureInPictureEnabled;

	$effect(() => {
		const options = { key: id, name };
		const link = src;
		untrack(() => track.use(link, options));
	});
	$effect(() => {
		const problem = track.problem;
		if (problem) untrack(() => onproblem?.(problem));
	});
	$effect(() => {
		if (track.playing) started = true;
	});
	onDestroy(() => {
		clearTimeout(idling);
		clearTimeout(saying);
		track.destroy();
	});

	// its length and first frame once it is on the screen, not for a page of them at once
	$effect(() => {
		const element = root;
		if (!element) return;
		if (untrack(() => autoplay)) {
			untrack(() => track.play());
			return;
		}
		const seen = new IntersectionObserver((entries) => {
			if (!entries.some((e) => e.isIntersecting)) return;
			seen.disconnect();
			track.load();
		});
		seen.observe(element);
		return () => seen.disconnect();
	});

	/** The video's own frame rate, for the steps, read off as it plays. */
	function pace(element: HTMLVideoElement) {
		if (!('requestVideoFrameCallback' in element)) return;
		let last: VideoFrameCallbackMetadata | null = null;
		let asked = 0;
		const next = (_: number, now: VideoFrameCallbackMetadata) => {
			if (last && now.presentedFrames > last.presentedFrames) {
				const each =
					(now.mediaTime - last.mediaTime) / (now.presentedFrames - last.presentedFrames);
				if (each > FRAME_RANGE_S[0] && each < FRAME_RANGE_S[1]) frame = each;
			}
			last = now;
			asked = element.requestVideoFrameCallback(next);
		};
		asked = element.requestVideoFrameCallback(next);
		return () => element.cancelVideoFrameCallback(asked);
	}

	/** Shows the controls, and lets them fade a while later. */
	function wake() {
		idle = false;
		clearTimeout(idling);
		idling = setTimeout(() => (idle = true), IDLE_MS);
	}

	function press() {
		if (track.problem) return;
		if (!touched || !started) {
			track.toggle();
			wake();
		} else if (track.playing && shown) idle = true;
		else wake();
	}

	async function fill() {
		if (document.fullscreenElement) await document.exitFullscreen().catch(() => {});
		else if (root?.requestFullscreen) await root.requestFullscreen().catch(() => {});
		else {
			// NOTE: an iPhone lets only the video itself fill the screen, with its own controls
			(
				video as (HTMLVideoElement & { webkitEnterFullscreen?: () => void }) | null
			)?.webkitEnterFullscreen?.();
		}
	}

	async function float() {
		if (document.pictureInPictureElement === video) await document.exitPictureInPicture();
		else await video?.requestPictureInPicture().catch(() => {});
	}

	function say(text: string, good: boolean) {
		said = { text, good };
		clearTimeout(saying);
		saying = setTimeout(() => (said = null), SAID_MS);
	}

	/** The frame shown goes into the message being written. */
	async function take() {
		if (!video || !onstill || taking) return;
		taking = true;
		try {
			const still = await stillOf(video, name);
			const refused = still ? onstill(still) : 'This frame could not be taken.';
			say(refused ?? 'In your message', !refused);
		} finally {
			taking = false;
		}
	}

	/**
	 * A key for the player, from the page around it.
	 *
	 * @param event - The key; taken from the page when the player acts on it.
	 */
	export function key(event: KeyboardEvent) {
		if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
		if (event.target instanceof HTMLInputElement || track.problem) return;
		// NOTE: on the whole screen the menus are inside the player, and their keys are theirs
		if (event.target instanceof Element && event.target.closest('[role=menu]')) return;
		// NOTE: Space on a button presses that button
		if (event.key === ' ' && event.target instanceof HTMLButtonElement) return;
		const asked = command(event.key);
		if (!asked || (asked.do === 'skip' && !arrows && !full)) return;
		event.preventDefault();
		event.stopPropagation();
		wake();
		if (asked.do === 'toggle') track.toggle();
		else if (asked.do === 'mute') track.toggleMuted();
		else if (asked.do === 'fullscreen') void fill();
		else if (asked.do === 'step') track.step(asked.by, frame);
		else track.seek(track.position + asked.by * STEP_S);
	}
</script>

<svelte:document
	onfullscreenchange={() => (full = root !== null && document.fullscreenElement === root)}
/>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (the keys of the controls in it; a click on the picture gives it the focus) -->
<div
	bind:this={root}
	bind:clientWidth={room}
	class={cn(
		'relative isolate aspect-(--ratio) h-auto w-[calc(var(--h)*var(--ratio))] max-w-full rounded-lg bg-black text-white outline-none [--h:24rem]',
		className,
		full && 'aspect-auto h-screen w-screen max-w-none rounded-none border-0',
		!shown && 'cursor-none'
	)}
	style:--ratio={ratio}
	role="group"
	aria-label={name}
	tabindex="-1"
	onkeydown={key}
	onfocusin={wake}
	onpointermove={(event) => event.pointerType === 'mouse' && wake()}
	onpointerleave={(event) => event.pointerType === 'mouse' && (idle = true)}
	data-testid={testid}
	data-playing={track.playing}
	data-controls={shown}
	data-problem={track.problem ?? undefined}
>
	<video
		bind:this={video}
		playsinline
		class="size-full rounded-[inherit] object-contain"
		tabindex="-1"
		onpointerdown={(event) => (touched = event.pointerType !== 'mouse')}
		onclick={press}
		ondblclick={() => !touched && void fill()}
		onloadedmetadata={({ currentTarget: v }) => {
			if (v.videoWidth && v.videoHeight) ratio = v.videoWidth / v.videoHeight;
		}}
		onloadeddata={() => (ready = true)}
		onemptied={() => (ready = false)}
		{@attach (element) => untrack(() => track.attach(element))}
		{@attach pace}
	></video>

	{#if track.problem}
		<div
			class="absolute inset-0 flex flex-col items-center justify-center gap-2 rounded-[inherit] bg-black/80 p-3 text-center text-sm"
			role="alert"
			data-testid="video-problem"
		>
			<p class="max-w-sm">{PROBLEMS[track.problem]}</p>
			<div class="flex gap-2">
				<button type="button" class="{CONTROL} gap-1.5 px-2" onclick={() => track.play()}>
					<RotateCcwIcon /> Try again
				</button>
				<a class="{CONTROL} gap-1.5 px-2" href={src} download={name}><DownloadIcon /> Download</a>
			</div>
		</div>
	{:else}
		<div class="pointer-events-none absolute inset-0 flex items-center justify-center gap-4">
			{#if track.playing && track.waiting}
				<LoaderCircleIcon class="size-10 animate-spin drop-shadow" />
			{:else if !track.playing && !scrubbing}
				{#if started && ready}
					<button
						type="button"
						class="{BIG} size-9"
						aria-label="One frame back"
						title="One frame back (,)"
						onclick={() => track.step(-1, frame)}
						data-testid="video-back"><StepBackIcon class="size-4" /></button
					>
				{/if}
				<button
					type="button"
					class="{BIG} size-14"
					aria-label="Play {name}"
					title="Play (Space)"
					onclick={() => track.play()}
					data-testid="video-play"
				>
					<PlayIcon class="size-6 translate-x-0.5 fill-current" />
				</button>
				{#if started && ready}
					<button
						type="button"
						class="{BIG} size-9"
						aria-label="One frame on"
						title="One frame on (.)"
						onclick={() => track.step(1, frame)}
						data-testid="video-on"><StepForwardIcon class="size-4" /></button
					>
				{/if}
			{/if}
		</div>
		<div
			class={cn(
				'absolute inset-x-0 bottom-0 flex flex-col rounded-b-[inherit] bg-linear-to-t from-black/80 to-transparent px-2 pt-6 pb-1 transition-opacity duration-200 motion-reduce:transition-none',
				full && 'px-4 pb-[max(0.5rem,env(safe-area-inset-bottom))]',
				!shown && 'pointer-events-none opacity-0'
			)}
			onpointerdown={wake}
			data-player-controls
		>
			<SeekBar
				{track}
				{name}
				live
				dark
				onscrub={(on) => (scrubbing = on)}
				testid="video-seek"
				class="mx-1 h-5"
			/>
			<div class="flex items-center">
				<button
					type="button"
					class={CONTROL}
					aria-label="{track.playing ? 'Pause' : 'Play'} {name}"
					title="{track.playing ? 'Pause' : 'Play'} (Space)"
					onclick={() => track.toggle()}
					data-testid="video-toggle"
				>
					{#if track.playing}<PauseIcon class="fill-current" />{:else}<PlayIcon
							class="fill-current"
						/>{/if}
				</button>
				<span class="mr-auto truncate px-1 text-xs tabular-nums" data-testid="video-at">
					{clock(track.position)}
					{#if !narrow}<span class="text-white/70">/ {clock(track.duration || NaN)}</span>{/if}
				</span>
				{#if onstill}
					<button
						type="button"
						class={CONTROL}
						disabled={!ready || taking}
						aria-label="Put this frame in your message to Claude"
						title="Put this frame in your message to Claude"
						onclick={take}
						data-testid="video-still"><ImagePlusIcon /></button
					>
				{/if}
				{#if !narrow}
					<Speed
						{track}
						bind:open={speeds}
						to={full && root ? root : undefined}
						testid="video-rate"
						class="{CONTROL} px-1"
					/>
				{/if}
				<Volume {track} class={CONTROL} />
				<Menu.Root bind:open={menu}>
					<Menu.Trigger
						class={CONTROL}
						aria-label="More for {name}"
						title="More"
						data-testid="video-more"><EllipsisVerticalIcon /></Menu.Trigger
					>
					<!-- NOTE: on the whole screen only what is inside the player shows -->
					<Menu.Content
						align="end"
						side="top"
						class="w-52"
						portalProps={{ to: full && root ? root : undefined }}
					>
						<Menu.CheckboxItem
							bind:checked={() => track.loop, (on) => track.setLoop(on)}
							data-testid="video-loop"><RepeatIcon /> Loop</Menu.CheckboxItem
						>
						{#if canPip}
							<Menu.Item onSelect={() => void float()}>
								<PictureInPicture2Icon /> Picture in picture
							</Menu.Item>
						{/if}
						<Menu.Item>
							{#snippet child({ props })}
								<a {...props} href={src} download={name}><DownloadIcon /> Download</a>
							{/snippet}
						</Menu.Item>
						{#if narrow}
							<Menu.Separator />
							<Menu.RadioGroup
								bind:value={() => String(track.rate), (rate) => track.setRate(Number(rate))}
							>
								{#each RATES as rate (rate)}
									<Menu.RadioItem value={String(rate)}>{rate}×</Menu.RadioItem>
								{/each}
							</Menu.RadioGroup>
						{/if}
					</Menu.Content>
				</Menu.Root>
				<button
					type="button"
					class={CONTROL}
					aria-label={full ? 'Leave the whole screen' : 'Fill the screen'}
					title="{full ? 'Leave the whole screen' : 'Fill the screen'} (f)"
					onclick={fill}
					data-testid="video-full"
				>
					{#if full}<MinimizeIcon />{:else}<MaximizeIcon />{/if}
				</button>
			</div>
		</div>
	{/if}
	<div class="pointer-events-none absolute inset-x-0 top-2 flex justify-center" role="status">
		{#if said}
			<span
				class="inline-flex items-center gap-1.5 rounded-full bg-black/80 px-3 py-1 text-xs"
				data-testid="video-said"
			>
				{#if said.good}<CheckIcon class="size-3.5 text-your-turn" />{/if}
				{said.text}
			</span>
		{/if}
	</div>
</div>
