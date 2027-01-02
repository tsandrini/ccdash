<script lang="ts">
	// The sessions open in a project, in a line: those at work or waiting
	// for you by name, the others too while there is room.
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { rowMenu } from '#lib/session-menu.js';
	import { active, ago } from '#lib/side-list.js';
	import { openRows } from '#lib/side-rows.js';

	let { ws, project }: { ws: string; project: string | null } = $props();

	const SHOWN = 6;
	const rows = $derived(
		openRows(
			live.list.filter(
				(s) =>
					s.activity !== 'gone' &&
					s.workspace === ws &&
					(project === null || (s.project ?? null) === project)
			),
			() => false
		).sort((a, b) => Number(active(b)) - Number(active(a)) || b.touched - a.touched)
	);
	let all = $state(false);
	const shown = $derived(all ? rows : rows.slice(0, SHOWN));
</script>

{#if rows.length}
	<div
		class="-mx-3 flex [scrollbar-width:none] items-center gap-1.5 overflow-x-auto px-3 @2xl:mx-0 @2xl:flex-wrap @2xl:px-0"
		aria-label="Sessions open here"
		role="group"
	>
		{#each shown as row (row.id)}
			<a
				href={row.href}
				class="flex max-w-64 shrink-0 items-center gap-1.5 rounded-full border bg-card px-2.5 py-1 text-xs hover:border-foreground/25 data-menu-open:border-ring pointer-coarse:py-2 {active(
					row
				)
					? ''
					: 'text-muted-foreground'}"
				title={row.line || row.title}
				{@attach contextMenu(() => rowMenu(row))}
			>
				<Mark turn={row.turn} running={row.running} small />
				<span class="truncate">{row.title}</span>
				<span class="shrink-0 text-muted-foreground tabular-nums"
					>{ago(live.now - (active(row) ? row.since : row.touched))}</span
				>
			</a>
		{/each}
		{#if rows.length > shown.length}
			<button
				type="button"
				class="shrink-0 rounded-full px-2 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
				onclick={() => (all = true)}>{rows.length - shown.length} more</button
			>
		{/if}
	</div>
{/if}
