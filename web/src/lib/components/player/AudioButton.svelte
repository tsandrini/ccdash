<script lang="ts">
	// A recording played from a chip or a row with no room for a player: a
	// round button whose ring fills as it plays. Where the playback is and
	// how long the recording is are its tooltip; why it does not play is its
	// tooltip and its label, and a click then tries again. It never starts
	// by itself, starting it pauses anything else the page plays, and it
	// plays at the page's speed. Where there is room: `AudioPlayer`, which
	// also seeks, loops and changes the speed.
	import { onDestroy, untrack } from 'svelte';
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import PauseIcon from '@lucide/svelte/icons/pause';
	import PlayIcon from '@lucide/svelte/icons/play';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import { clock, PROBLEMS } from '#lib/player/player.js';
	import { Track } from '#lib/player/track.svelte.js';
	import { cn } from '#lib/utils.js';

	let {
		src,
		name,
		id,
		class: className
	}: {
		/** Where the recording is: a link the browser may fetch (an attachment's `url`). */
		src: string;
		/** Its name: the button's label, and the lock screen's while it plays. */
		name: string;
		/** What tells it from other recordings (an attachment's id): a new
		 * link with the same id keeps the playback. Default: the link. */
		id?: string;
		/** Its size: `size-9` by default. */
		class?: string;
	} = $props();

	const RADIUS = 16;
	const AROUND = 2 * Math.PI * RADIUS;

	const track = new Track();
	const share = $derived(
		track.duration > 0 ? Math.min(1, Math.max(0, track.position / track.duration)) : 0
	);
	const where = $derived(`${clock(track.position)} of ${clock(track.duration || NaN)}`);
	// NOTE: no clock in the label: a screen reader would read it out at every second
	const label = $derived(
		track.problem
			? `${PROBLEMS[track.problem]} Try again to play ${name}`
			: `${track.playing ? 'Pause' : 'Play'} ${name}`
	);

	$effect(() => {
		const options = { key: id, name };
		const link = src;
		untrack(() => {
			track.use(link, options);
			track.load();
		});
	});
	onDestroy(() => track.destroy());
</script>

<button
	type="button"
	class={cn(
		'relative inline-flex size-9 shrink-0 items-center justify-center rounded-full bg-muted text-foreground outline-none hover:bg-accent focus-visible:ring-3 focus-visible:ring-ring/50 [&_svg]:pointer-events-none',
		className
	)}
	aria-label={label}
	title={track.problem ? PROBLEMS[track.problem] : where}
	onclick={() => track.toggle()}
	data-testid="audio-button"
	data-playing={track.playing}
	data-problem={track.problem ?? undefined}
>
	<svg class="absolute inset-0 size-full -rotate-90" viewBox="0 0 36 36" aria-hidden="true">
		<circle
			cx="18"
			cy="18"
			r={RADIUS}
			fill="none"
			stroke-width="2"
			class="stroke-muted-foreground/25"
		/>
		{#if share > 0}
			<circle
				cx="18"
				cy="18"
				r={RADIUS}
				fill="none"
				stroke-width="2"
				stroke-linecap="round"
				stroke-dasharray={AROUND}
				stroke-dashoffset={AROUND * (1 - share)}
				class="stroke-primary"
			/>
		{/if}
	</svg>
	{#if track.problem}
		<TriangleAlertIcon class="size-4 text-critical" />
	{:else if track.playing && track.waiting}
		<LoaderCircleIcon class="size-4 animate-spin" />
	{:else if track.playing}
		<PauseIcon class="size-3.5 fill-current" />
	{:else}
		<PlayIcon class="size-3.5 translate-x-px fill-current" />
	{/if}
</button>
