<!-- Ported from the author's own ACL module. -->
<script lang="ts">
	// How a selection differs from what is saved: a green `+N` for what is
	// added, a red `−M` for what is taken away, on a group for its members.
	// Nothing is drawn while nothing changed, so a mark on the screen
	// always means a change that is not saved yet.
	import type { SelectionDiff } from '#lib/permissions/groups.js';
	import { cn } from '#lib/utils.js';

	let {
		diff,
		class: className
	}: {
		/** What changed; null for nothing. */
		diff: SelectionDiff | null;
		class?: string;
	} = $props();

	const mark = 'rounded-full px-1.5 text-xs leading-5 font-semibold tabular-nums';
</script>

{#if diff}
	<span class={cn('inline-flex shrink-0 items-center gap-1', className)} data-testid="grant-diff">
		{#if diff.added}
			<span class={cn(mark, 'bg-good/15 text-good')}>
				<span aria-hidden="true">+{diff.added}</span>
				<span class="sr-only">{diff.added} added</span>
			</span>
		{/if}
		{#if diff.removed}
			<span class={cn(mark, 'bg-critical/15 text-critical')}>
				<span aria-hidden="true">−{diff.removed}</span>
				<span class="sr-only">{diff.removed} removed</span>
			</span>
		{/if}
	</span>
{/if}
