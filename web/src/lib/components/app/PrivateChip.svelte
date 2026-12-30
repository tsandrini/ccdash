<script lang="ts">
	// Private projects in the topbar: while a reveal runs, a chip with the
	// minutes it has left that hides them again; nothing otherwise, so a
	// screen at work does not say there is anything to show. Shift p
	// outside a field starts a reveal, or ends the one running.
	import { needs } from '#lib/access.svelte.js';
	import LockOpenIcon from '@lucide/svelte/icons/lock-open';
	import { onMount } from 'svelte';
	import { privacy } from '#lib/private.svelte.js';

	/** `small`: in the rail, over its foot. */
	let { small = false }: { small?: boolean } = $props();

	onMount(() => void privacy.load());

	function onkeydown(event: KeyboardEvent) {
		if (event.key !== 'P' || !event.shiftKey || event.ctrlKey || event.metaKey || event.altKey) {
			return;
		}
		const target = event.target;
		const field = 'input, textarea, select, [contenteditable], [role=dialog], .xterm';
		if (target instanceof Element && target.closest(field)) return;
		event.preventDefault();
		// NOTE: a press before the first answer waits for it
		const ready = privacy.view ? Promise.resolve() : privacy.load();
		void ready.then(() => {
			if (privacy.any) void privacy.toggle();
		});
	}
</script>

<svelte:window {onkeydown} />

{#if privacy.revealing}
	<button
		type="button"
		class="inline-flex items-center gap-1 rounded-full border border-warning/50 bg-warning/10 px-2 py-0.5 text-xs text-foreground hover:bg-warning/20 disabled:opacity-60"
		title="Private projects are shown for {privacy.minutesLeft} more min. Hide them now (Shift p)"
		disabled={privacy.busy}
		onclick={() => privacy.hide()}
		data-testid="private-chip"
		{...needs('private:view')}
	>
		<LockOpenIcon class="size-3.5" aria-hidden="true" />
		<span>{small ? `${privacy.minutesLeft}m` : `Private · ${privacy.minutesLeft} min`}</span>
		<span class="sr-only">: hide them now</span>
	</button>
{/if}
