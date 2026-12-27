<script lang="ts">
	// What runs under a session as one row of cells, one each: a square is a
	// subagent, a dot a session it started; filled in colour while it goes,
	// grey once it is done. Opens the list of them.
	import { plural } from '#lib/format.js';
	import type { Kid } from '#lib/side-list.js';

	let { kids, open, toggle }: { kids: Kid[]; open: boolean; toggle: () => void } = $props();

	const MAX = 12;
	const going = $derived(kids.filter((k) => k.turn !== 'rest').length);
	// NOTE: in the order they started, so a cell keeps its place
	const cells = $derived([...kids].sort((a, b) => a.started - b.started).slice(-MAX));
	const COLOR = {
		permission: 'bg-permission',
		your_turn: 'bg-your-turn',
		working: 'bg-working',
		rest: 'bg-sidebar-foreground/20'
	};
</script>

<button
	type="button"
	class="mb-0.5 ml-[1.375rem] flex max-w-[calc(100%-1.375rem)] items-center gap-2 rounded-sm px-2.5 py-1 text-xs text-muted-foreground hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground pointer-coarse:py-2"
	aria-expanded={open}
	title={kids.map((k) => `${k.turn === 'rest' ? '✓' : '•'} ${k.title}`).join('\n')}
	onclick={toggle}
	data-testid="side-squares"
>
	<span class="flex shrink-0 items-center gap-[3px]" aria-hidden="true">
		{#if kids.length > MAX}<span class="mr-0.5 tabular-nums">{kids.length - MAX}+</span>{/if}
		{#each cells as k (k.id)}
			<i
				class="size-[7px] shrink-0 transition-colors duration-500 {k.agent
					? 'rounded-[2px]'
					: 'rounded-full'} {COLOR[k.turn]}"
			></i>
		{/each}
	</span>
	<span class="min-w-0 truncate tabular-nums"
		>{going
			? `${going} of ${kids.length}${kids.length > MAX ? '' : ' at work'}`
			: `${plural(kids.length, 'agent')} done`}</span
	>
</button>
