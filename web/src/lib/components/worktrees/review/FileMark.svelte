<script lang="ts">
	// What became of a file, by shape and by colour: a green plus for a new
	// one, a red minus for one that is gone, a yellow dot for a change.
	import SquareDotIcon from '@lucide/svelte/icons/square-dot';
	import SquareMinusIcon from '@lucide/svelte/icons/square-minus';
	import SquarePlusIcon from '@lucide/svelte/icons/square-plus';
	import type { FileKind } from '#lib/review-tree.js';
	import { cn } from '#lib/utils.js';

	let { kind, class: className }: { kind: FileKind; class?: string } = $props();

	const MARKS = {
		new: [SquarePlusIcon, 'text-your-turn', 'New'],
		changed: [SquareDotIcon, 'text-amber-600 dark:text-warning', 'Changed'],
		deleted: [SquareMinusIcon, 'text-critical', 'Deleted']
	} as const;
	const [Icon, colour, label] = $derived(MARKS[kind]);
</script>

<Icon class={cn('size-3.5 shrink-0', colour, className)} role="img" aria-label={label} />
