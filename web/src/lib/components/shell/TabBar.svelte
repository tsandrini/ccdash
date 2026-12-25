<script lang="ts">
	// The phone's rail: at the bottom, under the thumb. Four places and the
	// plus in the middle; More holds the rest, in a sheet. In a view
	// (Insights, System, Settings) the last tab is that view, and its sheet
	// the view's pages. A session's page has no bar: there the bottom is the
	// composer's.
	import type { Component } from 'svelte';
	import { page } from '$app/state';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import { live } from '#lib/live/store.svelte.js';
	import { daily, viewOf, views, wantsOf } from '#lib/nav-views.js';
	import { rangeState } from '#lib/range.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { cn } from '#lib/utils.js';
	import MoreSheet from './MoreSheet.svelte';
	import NewMenu from './NewMenu.svelte';

	const PLACES = ['/', '/sessions', '/projects'];

	let sheet = $state<MoreSheet>();
	const path = $derived(page.url.pathname);
	const inScope = $derived(live.list.filter((s) => scope.covers(s)));
	const places = daily.filter((i) => PLACES.includes(i.href));
	const others = daily.filter((i) => !PLACES.includes(i.href));
	/** The view the page is in. */
	const here = $derived(viewOf(path));
	const further = $derived(Boolean(here) || others.some((i) => i.match(path)));
	const wanted = $derived(views.reduce((n, v) => n + wantsOf(v.groups), 0));
</script>

{#snippet face(Icon: Component, label: string, on: boolean, wants: number)}
	<span
		class={cn(
			'relative flex h-7 w-14 items-center justify-center rounded-full transition-colors',
			on && 'bg-sidebar-foreground/10'
		)}
	>
		<Icon class="size-5" />
		{#if wants}
			<span
				class="absolute -top-0.5 right-1 min-w-4 rounded-full bg-permission px-1 text-center text-[10px] leading-4 font-medium text-white tabular-nums"
				>{wants}</span
			>
		{/if}
	</span>
	{label}
{/snippet}

<nav
	class="z-20 grid shrink-0 grid-cols-5 items-center border-t bg-sidebar px-1 pt-1.5 pb-[max(0.375rem,env(safe-area-inset-bottom))] text-[11px] leading-none text-sidebar-foreground"
	aria-label="Areas"
	data-testid="tab-bar"
>
	{#each places as item, i (item.href)}
		{@const on = item.match(path)}
		{#if i === 2}
			<span class="flex justify-center"><NewMenu look="tab" /></span>
		{/if}
		<a
			href={rangeState.carry(item.href)}
			aria-current={on ? 'page' : undefined}
			class={cn(
				'flex flex-col items-center gap-1 py-1 text-sidebar-foreground/70',
				on && 'font-medium text-sidebar-foreground'
			)}
		>
			{@render face(
				item.icon,
				item.label,
				on,
				item.href === '/' ? (item.area?.badge?.(inScope) ?? 0) : 0
			)}
		</a>
	{/each}
	<button
		type="button"
		aria-haspopup="dialog"
		aria-expanded={Boolean(page.state.more)}
		class={cn(
			'flex flex-col items-center gap-1 py-1 text-sidebar-foreground/70',
			further && 'font-medium text-sidebar-foreground'
		)}
		data-testid="more"
		onclick={() => sheet?.open()}
	>
		{@render face(here?.icon ?? EllipsisIcon, here?.label ?? 'More', further, wanted)}
	</button>
</nav>

<MoreSheet bind:this={sheet} areas={others} />
