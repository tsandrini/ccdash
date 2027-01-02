<script lang="ts">
	// A project nobody touched for weeks: its name in a tile of one line,
	// what is open and how long ago it was touched.
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import LockIcon from '@lucide/svelte/icons/lock';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { Menu } from '#lib/menu.js';
	import { projectHref } from '#lib/notes.js';
	import { privacy } from '#lib/private.svelte.js';
	import { ago } from '#lib/side-list.js';
	import Quick from './Quick.svelte';
	import type { Standing } from './standing.js';

	let { s, menu }: { s: Standing; menu: () => Menu | null } = $props();
	const name = $derived(s.project ?? live.wsName(s.ws));
</script>

<article
	class="group/tile relative flex h-9 min-w-0 items-center gap-2 rounded-xl border bg-[color-mix(in_oklab,var(--card)_60%,var(--background))] px-3 text-sm transition-colors hover:border-foreground/25 hover:bg-card data-menu-open:border-ring pointer-coarse:h-11"
	data-testid="project-small"
	{@attach contextMenu(menu)}
>
	<h3 class="flex min-w-0 flex-1 items-center gap-1.5">
		<a
			href={projectHref(s.ws, s.project)}
			class="truncate text-foreground/80 after:absolute after:inset-0 after:rounded-xl"
			title={s.last || undefined}>{name}</a
		>
		{#if privacy.isPrivate(s.ws, s.project)}
			<LockIcon class="size-3 shrink-0 text-muted-foreground" aria-label="Private" />
		{/if}
	</h3>
	<span
		class="flex shrink-0 gap-2 text-xs text-muted-foreground tabular-nums pointer-fine:group-focus-within/tile:invisible pointer-fine:group-hover/tile:invisible"
	>
		{#if s.open}<span>{s.open} open</span>{/if}
		<span class="w-6 text-right">{s.touched ? ago(live.now - s.touched) : ''}</span>
	</span>
	<span class="relative z-[1] -mr-1.5 pointer-fine:hidden"
		><MoreButton label="Actions for {name}" {menu} /></span
	>
	<span
		class="absolute right-2 z-[1] hidden pointer-fine:group-focus-within/tile:block pointer-fine:group-hover/tile:block"
		><Quick {s} {name} {menu} /></span
	>
</article>
