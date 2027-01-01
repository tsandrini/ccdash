<script lang="ts">
	// What came of something done from a menu (`lib/told.svelte.ts`): over
	// the foot of the page for a moment, a click takes it away.
	import CheckIcon from '@lucide/svelte/icons/check';
	import { shell } from '#lib/shell.svelte.js';
	import { told } from '#lib/told.svelte.js';
</script>

<div
	class="pointer-events-none fixed inset-x-0 z-50 flex justify-center px-4 {shell.phone
		? 'bottom-[calc(4.5rem+env(safe-area-inset-bottom))]'
		: 'bottom-[max(1rem,env(safe-area-inset-bottom))]'}"
	aria-live={told.failed ? 'assertive' : 'polite'}
>
	{#if told.text}
		<button
			type="button"
			class="pointer-events-auto flex max-w-md animate-in items-center gap-2 rounded-lg border bg-popover px-3 py-2 text-left text-sm text-popover-foreground shadow-md fade-in-0 slide-in-from-bottom-2 {told.failed
				? 'border-critical/40 text-critical'
				: ''}"
			title="Take this away"
			data-testid="told"
			onclick={() => told.clear()}
			>{#if told.short}<CheckIcon class="size-4 shrink-0 text-your-turn" />{/if}{told.text}</button
		>
	{/if}
</div>
