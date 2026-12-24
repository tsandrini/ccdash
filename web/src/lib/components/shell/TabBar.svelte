<script lang="ts">
	// The phone's rail: at the bottom, under the thumb. Four places and the
	// plus in the middle; More holds the rest as tiles, with the theme. A
	// session's page has none: there the bottom is the composer's.
	import type { Component } from 'svelte';
	import { page } from '$app/state';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import ConnState from '#lib/components/app/ConnState.svelte';
	import ThemeToggle from '#lib/components/app/ThemeToggle.svelte';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { daily, isOffered, viewOf, views, wantsOf } from '#lib/nav-views.js';
	import { rangeState } from '#lib/range.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { cn } from '#lib/utils.js';
	import HelpButton from './HelpButton.svelte';
	import NewMenu from './NewMenu.svelte';

	const PLACES = ['/', '/sessions', '/projects'];

	let more = $state(false);
	const path = $derived(page.url.pathname);
	const inScope = $derived(live.list.filter((s) => scope.covers(s)));
	const places = $derived(daily.filter((i) => PLACES.includes(i.href)));
	const rest = $derived([
		...daily
			.filter((i) => !PLACES.includes(i.href) && isOffered(i))
			.map((i) => ({ ...i, on: i.match(path), wanted: 0 })),
		...views.map((v) => ({
			href: v.entry,
			label: v.label,
			icon: v.icon,
			on: viewOf(path)?.id === v.id,
			wanted: wantsOf(v.groups)
		}))
	]);
	const wanted = $derived(rest.reduce((n, r) => n + r.wanted, 0));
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
		aria-expanded={more}
		class={cn(
			'flex flex-col items-center gap-1 py-1 text-sidebar-foreground/70',
			rest.some((r) => r.on) && 'font-medium text-sidebar-foreground'
		)}
		onclick={() => (more = true)}
	>
		{@render face(
			EllipsisIcon,
			'More',
			rest.some((r) => r.on),
			wanted
		)}
	</button>
</nav>

<Sheet.Root bind:open={more}>
	<Sheet.Content
		side="bottom"
		class="gap-0 rounded-t-2xl p-0 pb-[env(safe-area-inset-bottom)]"
		showCloseButton={false}
		data-testid="more-sheet"
	>
		<i class="mx-auto mt-2 h-1 w-9 rounded-full bg-foreground/15" aria-hidden="true"></i>
		<Sheet.Title class="sr-only">More</Sheet.Title>
		<Sheet.Description class="sr-only">The other areas, the theme and the help</Sheet.Description>
		<div class="grid grid-cols-4 gap-1 p-3">
			{#each rest as r (r.href)}
				<a
					href={rangeState.carry(r.href)}
					aria-current={r.on ? 'page' : undefined}
					onclick={() => (more = false)}
					class={cn(
						'relative flex flex-col items-center gap-2 rounded-xl px-1 py-3 text-xs active:bg-accent',
						r.on && 'bg-accent font-medium'
					)}
				>
					<r.icon class="size-6 opacity-80" />
					<span class="max-w-full truncate">{r.label}</span>
					{#if r.wanted}
						<span
							class="absolute top-1.5 right-4 min-w-4 rounded-full bg-permission px-1 text-center text-[10px] leading-4 font-medium text-white tabular-nums"
							>{r.wanted}</span
						>
					{/if}
				</a>
			{/each}
		</div>
		<div class="flex items-center gap-2 border-t px-4 py-2.5 text-sm text-muted-foreground">
			<ConnState />
			<span class="min-w-0 flex-1 truncate">{live.host}</span>
			<ThemeToggle />
			<HelpButton onclick={() => (more = false)} />
		</div>
	</Sheet.Content>
</Sheet.Root>
