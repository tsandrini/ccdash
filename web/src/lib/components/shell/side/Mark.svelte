<script lang="ts" module>
	import type { Turn } from '#lib/side-list.js';

	const SAYS: Record<Turn, string> = {
		permission: 'Asks for permission',
		your_turn: 'Your turn',
		working: 'Working',
		rest: 'Open'
	};
</script>

<script lang="ts">
	// A session's mark. The colour says whose turn it is, the filling
	// whether a process runs it.
	let {
		turn,
		running,
		small = false
	}: { turn: Turn; running: boolean; small?: boolean } = $props();
	const COLOR: Record<Turn, string> = {
		permission: 'text-permission',
		your_turn: 'text-your-turn',
		working: 'text-working',
		rest: 'text-muted-foreground'
	};
</script>

<svg
	viewBox="0 0 14 14"
	class="{small ? 'size-3' : 'size-3.5'} shrink-0 {COLOR[turn]}"
	fill="none"
	stroke="currentColor"
	role="img"
	aria-label={turn === 'rest' && !running ? 'Not running' : SAYS[turn]}
>
	{#if turn === 'working'}
		<circle cx="7" cy="7" r="5" stroke-width="2" opacity="0.25" />
		<path
			d="M7 2a5 5 0 0 1 5 5"
			stroke-width="2"
			stroke-linecap="round"
			class="origin-center motion-safe:animate-spin"
		/>
	{:else if turn === 'permission'}
		<circle cx="7" cy="7" r="6.5" fill="currentColor" stroke="none" />
		<path d="M7 3.6v4M7 10.2v.1" stroke="white" stroke-width="1.7" stroke-linecap="round" />
	{:else if turn === 'your_turn'}
		{#if running}<circle cx="7" cy="7" r="4.5" fill="currentColor" stroke="none" />
		{:else}<circle cx="7" cy="7" r="3.75" stroke-width="1.75" />{/if}
	{:else if running}
		<circle cx="7" cy="7" r="3.5" fill="currentColor" stroke="none" opacity="0.6" />
	{:else}
		<circle cx="7" cy="7" r="2.75" stroke-width="1.25" opacity="0.55" />
	{/if}
</svg>
