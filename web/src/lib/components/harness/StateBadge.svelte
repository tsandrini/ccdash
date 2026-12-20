<script lang="ts">
	// How an entry stands or what state a version is in, as a dot and a word.
	import type { HarnessState } from '#lib/api/types.js';
	import { STANDING_LABEL, STATE_LABEL, type Standing } from '#lib/harness.js';
	import { cn } from '#lib/utils.js';

	let {
		state,
		class: className
	}: { state: HarnessState | Standing | 'unpublished'; class?: string } = $props();

	const DOT: Record<HarnessState | Standing, string> = {
		published: 'bg-good',
		draft: 'bg-warning',
		replaced: 'bg-idle',
		rejected: 'bg-critical',
		withdrawn: 'bg-idle opacity-50',
		removed: 'bg-critical',
		unpublished: 'bg-idle opacity-50'
	};
	const label = $derived(
		state in STATE_LABEL ? STATE_LABEL[state as HarnessState] : STANDING_LABEL[state as Standing]
	);
</script>

<span
	class={cn(
		'inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-xs whitespace-nowrap',
		className
	)}
	data-state={state}
>
	<i class={cn('inline-block size-2 rounded-full', DOT[state])} aria-hidden="true"></i>
	{label}
</span>
