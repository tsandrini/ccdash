<script lang="ts">
	// What came of something done from a menu (`lib/told.svelte.ts`): over
	// the foot of the page for a moment, a click takes it away.
	import { told } from '#lib/told.svelte.js';
</script>

<div
	class="pointer-events-none fixed inset-x-0 bottom-[max(1rem,env(safe-area-inset-bottom))] z-50 flex justify-center px-4 max-md:bottom-[calc(4.5rem+env(safe-area-inset-bottom))]"
	aria-live={told.failed ? 'assertive' : 'polite'}
>
	{#if told.text}
		<button
			type="button"
			class="pointer-events-auto max-w-md rounded-lg border bg-popover px-3 py-2 text-left text-sm text-popover-foreground shadow-md motion-safe:animate-in motion-safe:fade-in-0 motion-safe:slide-in-from-bottom-2 {told.failed
				? 'border-critical/40 text-critical'
				: ''}"
			title="Take this away"
			data-testid="told"
			onclick={() => told.clear()}>{told.text}</button
		>
	{/if}
</div>
