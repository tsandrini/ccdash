<script lang="ts">
	// The sound of the page's players: a click turns it off and on, and with
	// a mouse or the keyboard a slider above it sets how loud. Every player
	// shows the same. On a phone only the click: its own buttons set the
	// volume.
	import Volume1Icon from '@lucide/svelte/icons/volume-1';
	import Volume2Icon from '@lucide/svelte/icons/volume-2';
	import VolumeXIcon from '@lucide/svelte/icons/volume-x';
	import { volumeSettable, type Track } from '#lib/player/track.svelte.js';
	import { cn } from '#lib/utils.js';

	let {
		track,
		class: className
	}: {
		track: Track;
		/** The button's looks. */
		class?: string;
	} = $props();

	const label = $derived(track.muted ? 'Sound on' : 'Sound off');
</script>

<div class="group/volume relative flex">
	<button
		type="button"
		class={cn(className)}
		aria-label={label}
		title="{label} (M)"
		onclick={() => track.toggleMuted()}
		data-testid="player-mute"
		data-muted={track.muted}
	>
		{#if track.muted}
			<VolumeXIcon />
		{:else if track.volume < 0.5}
			<Volume1Icon />
		{:else}
			<Volume2Icon />
		{/if}
	</button>
	{#if volumeSettable()}
		<!-- NOTE: the padding bridges the way from the button to the slider -->
		<div
			class="absolute bottom-full left-1/2 z-20 hidden -translate-x-1/2 pb-1 group-hover/volume:block group-has-focus-visible/volume:block"
		>
			<div class="rounded-md bg-black/80 px-1.5 py-2">
				<input
					type="range"
					min="0"
					max="1"
					step="0.05"
					value={track.volume}
					aria-label="Volume"
					class="block h-20 w-4 cursor-pointer accent-white [direction:rtl] [writing-mode:vertical-lr]"
					oninput={(event) => track.setVolume(event.currentTarget.valueAsNumber)}
					data-testid="player-volume"
				/>
			</div>
		</div>
	{/if}
</div>
