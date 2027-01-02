<script lang="ts" module>
	import { live } from '#lib/live/store.svelte.js';

	const HUES = [255, 150, 45, 320, 200, 95, 20, 285];
	/** A workspace's own hue (oklch), the same wherever it stands. */
	export const wsHue = (id: string) => HUES[Math.max(0, live.workspaces.indexOf(id)) % HUES.length];
</script>

<script lang="ts">
	// A workspace as a small coloured tile with its first letters, the same
	// colour wherever it stands.
	import { cn } from '#lib/utils.js';

	let {
		id,
		letters = 1,
		class: className = ''
	}: { id: string; letters?: number; class?: string } = $props();
	const hue = $derived(wsHue(id));
</script>

<span
	class={cn(
		'flex shrink-0 items-center justify-center rounded-[4px] font-semibold text-white uppercase',
		className
	)}
	style:background="oklch(0.56 0.14 {hue})"
	aria-hidden="true">{live.wsName(id).slice(0, letters)}</span
>
