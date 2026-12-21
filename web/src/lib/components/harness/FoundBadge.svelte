<script lang="ts">
	// How what lies on disk stands to the hub's entries, as a dot and a word.
	import { FOUND_STATE_LABEL, type FoundState } from '#lib/harness-found.js';
	import { cn } from '#lib/utils.js';

	let {
		state,
		title,
		class: className
	}: { state: FoundState; title?: string; class?: string } = $props();

	const DOT: Record<FoundState, string> = {
		absent: 'bg-idle',
		differs: 'bg-warning',
		split: 'bg-critical',
		waiting: 'bg-warning',
		same: 'bg-good',
		unread: 'bg-idle opacity-50'
	};
</script>

<span
	class={cn(
		'inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-xs whitespace-nowrap',
		className
	)}
	{title}
	data-state={state}
	data-testid="found-state"
>
	<i class={cn('inline-block size-2 rounded-full', DOT[state])} aria-hidden="true"></i>
	{FOUND_STATE_LABEL[state]}
</span>
