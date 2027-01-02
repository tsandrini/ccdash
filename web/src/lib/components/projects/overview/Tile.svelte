<script lang="ts">
	// A project as a tile: its name, two lines of what goes on there (the
	// sessions at work, else what was done last), what is open and how long
	// ago it was touched. Every tile is as tall as the others.
	import LockIcon from '@lucide/svelte/icons/lock';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { Menu } from '#lib/menu.js';
	import { projectHref } from '#lib/notes.js';
	import { privacy } from '#lib/private.svelte.js';
	import { ago } from '#lib/side-list.js';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import Going from './Going.svelte';
	import Quick from './Quick.svelte';
	import type { Standing } from './standing.js';

	let {
		s,
		menu,
		where = false
	}: {
		s: Standing;
		menu: () => Menu | null;
		/** Name its workspace too. */
		where?: boolean;
	} = $props();

	const name = $derived(s.project ?? live.wsName(s.ws));
	const href = $derived(projectHref(s.ws, s.project));
	const going = $derived(s.going.slice(0, 2));
</script>

<article
	class="group/tile relative flex h-full min-w-0 flex-col gap-1 rounded-xl border bg-card px-3 pt-2.5 pb-2 text-sm transition-colors hover:border-foreground/25 data-menu-open:border-ring"
	data-testid="project-tile"
	{@attach contextMenu(menu)}
>
	<h3 class="flex items-baseline gap-1.5">
		<a {href} class="truncate font-semibold after:absolute after:inset-0 after:rounded-xl">{name}</a
		>
		{#if where}<span class="truncate text-xs text-muted-foreground">{live.wsName(s.ws)}</span>{/if}
		{#if privacy.isPrivate(s.ws, s.project)}
			<LockIcon class="size-3 shrink-0 self-center text-muted-foreground" aria-label="Private" />
		{/if}
	</h3>
	<div class="flex h-9 flex-col gap-0.5 text-xs leading-[1.1rem]">
		{#each going as row (row.id)}<Going {row} />{/each}
		{#if going.length < 2}
			<p class="{going.length ? 'truncate' : 'line-clamp-2'} text-muted-foreground" title={s.last}>
				{s.last || (going.length ? '' : 'Nothing logged yet')}
			</p>
		{/if}
	</div>
	<div class="relative mt-auto flex h-6 items-center gap-2 text-xs text-muted-foreground">
		<span class="tabular-nums"
			>{#if s.high}<span class="mr-2 text-permission">{s.high} high</span>{/if}{s.open
				? `${s.open} open`
				: 'No open issues'}</span
		>
		<span
			class="ml-auto tabular-nums pointer-fine:group-focus-within/tile:invisible pointer-fine:group-hover/tile:invisible"
			>{s.touched ? ago(live.now - s.touched) : ''}</span
		>
		<span class="relative z-[1] -mr-1.5 pointer-fine:hidden"
			><MoreButton label="Actions for {name}" {menu} /></span
		>
		<span
			class="absolute -right-1 z-[1] hidden bg-card pl-2 pointer-fine:group-focus-within/tile:block pointer-fine:group-hover/tile:block"
			><Quick {s} {name} {menu} /></span
		>
	</div>
</article>
