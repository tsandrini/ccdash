<script lang="ts">
	// The sheet over a phone's page: the areas the tab bar has no place for,
	// as tiles, and one level in, a view's pages (Insights, System,
	// Settings). Opened within a view it starts at that view's pages.
	//
	// Open, it is a history entry of the page (`page.state.more`, shallow
	// routing): Back closes it and stays on the page, and the page picked in
	// it takes the entry's place.
	import { tick, type Component } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import ConnState from '#lib/components/app/ConnState.svelte';
	import ThemeToggle from '#lib/components/app/ThemeToggle.svelte';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { help } from '#lib/help.svelte.js';
	import { plainClick } from '#lib/lightbox.js';
	import { live } from '#lib/live/store.svelte.js';
	import { isOffered, viewOf, views, wantsOf, type NavItem, type NavView } from '#lib/nav-views.js';
	import { rangeState } from '#lib/range.svelte.js';
	import { settingsSearch } from '#lib/settings-search.svelte.js';
	import { cn } from '#lib/utils.js';
	import HelpButton from './HelpButton.svelte';

	let {
		areas
	}: {
		/** The daily areas that are not in the tab bar. */
		areas: NavItem[];
	} = $props();

	const path = $derived(page.url.pathname);
	const here = $derived(viewOf(path));
	/** The view whose pages are shown; none: the areas. */
	let level = $state.raw(viewOf(page.url.pathname));
	let up = $state<HTMLElement | null>(null);
	const tiles = $state<Record<string, HTMLElement | null>>({});
	let leaving = false;
	/** The help is shown once the sheet is away, for the focus to come back to the tab. */
	let helping = false;

	$effect.pre(() => {
		if (!page.state.more) leaving = false;
	});

	/** Opens the sheet, at the pages of the view the page is in. */
	export function open() {
		level = here;
		// NOTE: a write that a newer one overtakes rejects ("navigation aborted")
		goto(location.pathname + location.search + location.hash, {
			shallow: true,
			state: { ...page.state, more: true }
		}).catch(() => {});
	}

	function close() {
		// NOTE: once: a second step back would leave the page
		if (!page.state.more || leaving) return;
		leaving = true;
		history.back();
	}

	async function enter(view: NavView) {
		level = view;
		await tick();
		up?.focus();
	}

	async function leave() {
		const from = level;
		level = undefined;
		await tick();
		if (from) tiles[from.id]?.focus();
	}

	function pick(event: MouseEvent & { currentTarget: HTMLAnchorElement }) {
		if (!plainClick(event)) return;
		settingsSearch.query = '';
		if (event.currentTarget.href !== location.href) return;
		// NOTE: the page it is on already: a link there would leave a second entry of it
		event.preventDefault();
		close();
	}
</script>

{#snippet count(wants: number, at: string)}
	{#if wants}
		<span
			class={cn(
				'min-w-4 rounded-full bg-permission px-1 text-center text-[10px] leading-4 font-medium text-white tabular-nums',
				at
			)}>{wants}</span
		>
	{/if}
{/snippet}

{#snippet face(Icon: Component, label: string, wants: number)}
	<Icon class="size-6 opacity-80" />
	<span class="max-w-full truncate">{label}</span>
	{@render count(wants, 'absolute top-1.5 right-4')}
{/snippet}

<Sheet.Root
	open={Boolean(page.state.more)}
	onOpenChange={(shown) => {
		if (!shown) close();
	}}
	onOpenChangeComplete={(shown) => {
		if (shown || !helping) return;
		helping = false;
		help.show();
	}}
>
	<Sheet.Content
		side="bottom"
		class="max-h-[85dvh] gap-0 rounded-t-2xl p-0 pb-[env(safe-area-inset-bottom)]"
		showCloseButton={false}
		data-testid="more-sheet"
	>
		<i class="mx-auto mt-2 h-1 w-9 shrink-0 rounded-full bg-foreground/15" aria-hidden="true"></i>
		<Sheet.Title class="sr-only">{level?.label ?? 'More'}</Sheet.Title>
		<Sheet.Description class="sr-only">
			{level ? 'Its pages' : 'The other areas, the theme and the help'}
		</Sheet.Description>
		{#if level}
			<div
				class="flex min-h-0 animate-in flex-col gap-1 overflow-y-auto px-3 pt-1 pb-3 duration-200 fade-in slide-in-from-right-6 motion-reduce:animate-none"
				data-testid="more-pages"
			>
				<button
					bind:this={up}
					type="button"
					class="flex items-center gap-2.5 self-start rounded-lg py-2 pr-3 pl-1.5 text-base font-semibold active:bg-accent"
					aria-label="{level.label}: back to all areas"
					onclick={leave}
				>
					<ArrowLeftIcon class="size-5 opacity-70" />
					{level.label}
				</button>
				<nav class="flex flex-col gap-2" aria-label={level.label}>
					{#each level.groups as group, i (i)}
						<div class="flex flex-col gap-1">
							{#if group.label}
								<h3 class="px-2 text-xs text-muted-foreground">{group.label}</h3>
							{/if}
							<div class="grid grid-cols-2 gap-1">
								{#each group.items.filter(isOffered) as item (item.href)}
									{@const on = item.match(path)}
									<a
										href={rangeState.carry(item.href)}
										aria-current={on ? 'page' : undefined}
										data-sveltekit-replacestate
										onclick={pick}
										class={cn(
											'flex min-h-12 min-w-0 items-center gap-2.5 rounded-xl px-3 text-[15px] active:bg-accent',
											on && 'bg-accent font-medium'
										)}
									>
										<item.icon class="size-5 shrink-0 opacity-80" />
										<span class="truncate">{item.label}</span>
										{@render count(item.wants?.() ?? 0, 'ml-auto')}
									</a>
								{/each}
							</div>
						</div>
					{/each}
				</nav>
			</div>
		{:else}
			{@const tile =
				'relative flex flex-col items-center gap-2 rounded-xl px-1 py-3 text-xs active:bg-accent'}
			<div class="grid grid-cols-4 gap-1 p-3">
				{#each areas.filter(isOffered) as area (area.href)}
					{@const on = area.match(path)}
					<a
						href={rangeState.carry(area.href)}
						aria-current={on ? 'page' : undefined}
						data-sveltekit-replacestate
						onclick={pick}
						class={cn(tile, on && 'bg-accent font-medium')}
					>
						{@render face(area.icon, area.label, 0)}
					</a>
				{/each}
				{#each views as view (view.id)}
					<button
						bind:this={tiles[view.id]}
						type="button"
						class={cn(tile, here?.id === view.id && 'bg-accent font-medium')}
						onclick={() => enter(view)}
					>
						{@render face(view.icon, view.label, wantsOf(view.groups))}
					</button>
				{/each}
			</div>
		{/if}
		<div
			class="flex shrink-0 items-center gap-2 border-t px-4 py-2.5 text-sm text-muted-foreground"
		>
			<ConnState />
			<span class="min-w-0 flex-1 truncate">{live.host}</span>
			<ThemeToggle />
			<HelpButton
				onclick={() => {
					helping = true;
					close();
				}}
			/>
		</div>
	</Sheet.Content>
</Sheet.Root>
