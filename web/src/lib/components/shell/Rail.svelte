<script lang="ts">
	// The areas as a rail that never changes, and beside it the pane with
	// what is in the area. On a tablet held upright the pane slides over
	// the page instead, which is inert meanwhile (`+layout.svelte`); the
	// rail stays in reach. On a screen of little height the rail drops its
	// names (they are on hover), so it never has to scroll.
	import type { Component } from 'svelte';
	import { prefersReducedMotion } from 'svelte/motion';
	import { fade, fly } from 'svelte/transition';
	import { page } from '$app/state';
	import ResizeHandle from '#lib/components/app/ResizeHandle.svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { daily, isOffered, viewOf, views, wantsOf } from '#lib/nav-views.js';
	import { rangeState } from '#lib/range.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import { cn } from '#lib/utils.js';
	import HelpButton from './HelpButton.svelte';
	import NewMenu from './NewMenu.svelte';
	import Pane from './Pane.svelte';

	const path = $derived(page.url.pathname);
	const view = $derived(viewOf(path));
	const inScope = $derived(live.list.filter((s) => scope.covers(s)));
	const still = $derived(prefersReducedMotion.current);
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
	<a
		href="/"
		class="flex h-12 shrink-0 items-center"
		title={live.host ? `ccdash on ${live.host}` : 'ccdash'}
	>
		<img src="/icon.svg" alt="ccdash" width="22" height="22" />
	</a>
	<NewMenu class="mb-2 shrink-0" />
	<nav class="flex w-full flex-1 flex-col items-center gap-0.5" aria-label="Areas">
		{#each daily.filter(isOffered) as item (item.href)}
			{@render spot(
				item.href,
				item.label,
				item.icon,
				item.match(path),
				item.href === '/' ? (item.area?.badge?.(inScope) ?? 0) : 0
			)}
		{/each}
		<span class="min-h-2 flex-1"></span>
		{#each views as v (v.id)}
			{@render spot(v.entry, v.label, v.icon, view?.id === v.id, wantsOf(v.groups))}
		{/each}
	</nav>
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
		transition:fade={{ duration: still ? 0 : 120 }}
		onclick={() => shell.closePane()}
	></button>
	<div
		class="@container/pane fixed inset-y-0 left-[4.5rem] z-20 flex w-72 flex-col border-r border-sidebar-border bg-sidebar text-sidebar-foreground shadow-xl outline-none"
		role="dialog"
		aria-label={view?.label ?? 'Sessions'}
		tabindex="-1"
		transition:fly={{ x: -40, duration: still ? 0 : 160 }}
		data-testid="shell-pane"
		{@attach (node) => node.focus()}
	>
		<Pane />
	</div>
{/if}
