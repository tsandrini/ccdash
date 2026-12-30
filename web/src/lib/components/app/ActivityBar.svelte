<script lang="ts">
	// The thin line along the top of the page while something is being
	// waited for: a request the user's own action made, a navigation, or the
	// hub itself, when the connection to it was lost. A
	// runner goes to and fro for as long as it takes: nothing knows how far
	// along the work is, so nothing says so. One of it, in the shell.
	import { navigating } from '$app/state';
	import { activity, activityShown } from '#lib/activity.svelte.js';
	import { live } from '#lib/live/store.svelte.js';

	$effect(() => {
		if (navigating.to) return activity.begin();
	});
	/** What is shown may be old. */
	const cut = $derived(
		live.ready && (live.conn.kind === 'reconnecting' || live.conn.kind === 'connecting')
	);
	$effect(() => {
		if (cut) return activity.begin();
	});
</script>

<div
	class="activity pointer-events-none fixed inset-x-0 top-0 z-60 h-[3px] overflow-hidden bg-primary/20"
	class:active={activityShown.visible}
	role="progressbar"
	aria-label="Loading"
	aria-hidden={!activityShown.visible}
	data-testid="activity-bar"
>
	<div class="runner h-full w-[30%] bg-primary"></div>
</div>

<style>
	.activity {
		opacity: 0;
		transition: opacity 200ms ease-out;
	}
	.activity.active {
		opacity: 1;
		transition-duration: 0s;
	}
	/* paused, not removed, while hidden: it stands still under the fade instead of jumping */
	.runner {
		animation: to-and-fro 1.4s ease-in-out infinite alternate;
		animation-play-state: paused;
	}
	.activity.active .runner {
		animation-play-state: running;
	}
	/* 30 % wide: its right edge meets the line's at (100 − 30) / 30 of its own width */
	@keyframes to-and-fro {
		to {
			transform: translateX(233.333%);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.runner {
			width: 100%;
			animation: none;
		}
	}
</style>
