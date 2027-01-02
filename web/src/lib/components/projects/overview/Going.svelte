<script lang="ts">
	// A session of a project that is at work or waits for you, in a line.
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { ago, type SideRow } from '#lib/side-list.js';

	let { row }: { row: SideRow } = $props();
</script>

<a
	href={row.href}
	class="relative z-[1] flex min-w-0 items-center gap-1.5 hover:underline"
	title={row.line || row.title}
>
	<Mark turn={row.turn} running={row.running} small />
	<span class="truncate text-foreground">{row.title}</span>
	<span class="shrink-0 text-muted-foreground tabular-nums">{ago(live.now - row.since)}</span>
</a>
