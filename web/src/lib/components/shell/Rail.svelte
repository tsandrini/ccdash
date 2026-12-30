<script lang="ts">
	// The areas as a rail that never changes, and beside it the pane with
	// what is in the area. On a tablet held upright the pane slides over
	// the page instead, which is inert meanwhile (`+layout.svelte`); the
	// rail stays in reach. On a screen of little height the rail drops its
	// names (they are on hover), so it never has to scroll.
	import type { Component } from 'svelte';
	import { motion } from '#lib/motion.svelte.js';
	import { fade, fly } from 'svelte/transition';
	import { page } from '$app/state';
	import ResizeHandle from '#lib/components/app/ResizeHandle.svelte';
	import { layout } from '#lib/layout.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { daily, isOffered, viewOf, views, wantsOf } from '#lib/nav-views.js';
	import { rangeState } from '#lib/range.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import { cn } from '#lib/utils.js';
	import SearchIcon from '@lucide/svelte/icons/search';
	import PrivateChip from '#lib/components/app/PrivateChip.svelte';
	import ThemeToggle from '#lib/components/app/ThemeToggle.svelte';
	import { palette } from '#lib/palette.svelte.js';
	import HelpButton from './HelpButton.svelte';
	import NewMenu from './NewMenu.svelte';
	import Pane from './Pane.svelte';

	const path = $derived(page.url.pathname);
	const view = $derived(viewOf(path));
	/** ccdash's own things are here, and in the pane's head. */
	const own = $derived(layout.now.scope === 'side');
	const inScope = $derived(live.list.filter((s) => scope.covers(s)));
</script>

<svelte:window
	onkeydown={(event) => {
		if (event.key !== 'Escape' || !shell.peek || event.defaultPrevented) return;
		event.preventDefault();
		shell.closePane();
	}}
/>

{#snippet spot(href: string, label: string, Icon: Component, active: boolean, wants: number)}
	<a
		href={rangeState.carry(href)}
		aria-current={active ? 'page' : undefined}
		title={wants ? `${label}: ${wants} need you` : label}
		class={cn(
			'group/spot relative flex w-full shrink-0 flex-col items-center gap-1 rounded-md py-1.5 text-[10px] leading-none text-sidebar-foreground/70 hover:text-sidebar-foreground',
			active && 'font-medium text-sidebar-foreground'
		)}
	>
		<span
			class={cn(
				'flex h-7 w-11 items-center justify-center rounded-full transition-colors group-hover/spot:bg-sidebar-foreground/5',
				active && 'bg-sidebar-foreground/10 group-hover/spot:bg-sidebar-foreground/10'
			)}><Icon class="size-[18px]" /></span
		>
		<span class="[@media(max-height:760px)]:sr-only">{label}</span>
		{#if wants}
			<span
				class="absolute top-0.5 right-1 min-w-4 rounded-full bg-permission px-1 text-center text-[10px] leading-4 font-medium text-white tabular-nums"
				aria-hidden="true">{wants}</span
			>
		{/if}
	</a>
{/snippet}

<div
	class="z-30 flex h-full w-[4.5rem] shrink-0 flex-col items-center gap-0.5 overflow-y-auto border-r border-sidebar-border bg-sidebar px-1.5 pb-3 text-sidebar-foreground"
>
	{#if layout.now.scope === 'strip'}<span class="h-2 shrink-0"></span>
	{:else}
		<a
			href="/"
			class="flex h-12 shrink-0 items-center"
			title={own
				? `ccdash${live.host ? ` on ${live.host}` : ''}: ${live.conn.text}`
				: live.host
					? `ccdash on ${live.host}`
					: 'ccdash'}
		>
			<img src="/icon.svg" alt="ccdash" width="22" height="22" />
		</a>
	{/if}
	<NewMenu class="mb-2 shrink-0" />
	{#if own}
		<button
			type="button"
			class="group/spot flex w-full shrink-0 flex-col items-center gap-1 rounded-md py-1.5 text-[10px] leading-none text-sidebar-foreground/70 hover:text-sidebar-foreground"
			title="Search everything (Ctrl k)"
			aria-label="Search everything (Ctrl k)"
			data-testid="rail-search"
			onclick={() => palette.show()}
			><span
				class="flex h-7 w-11 items-center justify-center rounded-full transition-colors group-hover/spot:bg-sidebar-foreground/5"
				><SearchIcon class="size-[18px]" /></span
			><span class="[@media(max-height:760px)]:sr-only">Search</span></button
		>
	{/if}
	<nav class="flex w-full flex-1 flex-col items-center gap-0.5" aria-label="Areas">
		{#each daily.filter(isOffered) as item (item.href)}
			{@render spot(
				item.href,
				item.label,
				item.icon,
				item.match(path),
				item.area?.badge?.(inScope) ?? 0
			)}
		{/each}
		<span class="min-h-2 flex-1"></span>
		{#each views as v (v.id)}
			{@render spot(v.entry, v.label, v.icon, view?.id === v.id, wantsOf(v.groups))}
		{/each}
	</nav>
	{#if own}
		<PrivateChip small />
		<ThemeToggle size="icon-sm" side="right" />
	{/if}
	<HelpButton class="mt-2" />
</div>

{#if shell.docked}
	<div
		class="@container/pane relative flex h-full w-72 shrink-0 flex-col border-r border-sidebar-border bg-sidebar text-sidebar-foreground"
		data-testid="shell-pane"
	>
		<Pane />
		<ResizeHandle name="pane" label="The pane" edge="right" min={11} max={28} keep={38} />
	</div>
{:else if shell.peek}
	<button
		type="button"
		class="fixed inset-0 z-20 bg-black/20"
		aria-label="Close the pane"
		tabindex="-1"
		transition:fade={{ duration: motion.fade(120) }}
		onclick={() => shell.closePane()}
	></button>
	<div
		class="@container/pane fixed inset-y-0 left-[4.5rem] z-20 flex w-72 flex-col border-r border-sidebar-border bg-sidebar text-sidebar-foreground shadow-xl outline-none"
		role="dialog"
		aria-label={view?.label ?? 'Sessions'}
		tabindex="-1"
		transition:fly={{ x: motion.still ? 0 : -40, duration: motion.fade(160) }}
		data-testid="shell-pane"
		{@attach (node) => node.focus()}
	>
		<Pane />
	</div>
{/if}
