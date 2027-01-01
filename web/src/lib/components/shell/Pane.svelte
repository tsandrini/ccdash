<script lang="ts">
	// What stands beside the rail: the open sessions, or in a view its
	// pages. A phone has the view's pages in `MoreSheet`.
	import { page } from '$app/state';
	import SearchBox from '#lib/components/data-table/SearchBox.svelte';
	import { isOffered, viewOf } from '#lib/nav-views.js';
	import { rangeState } from '#lib/range.svelte.js';
	import { settingsSearch } from '#lib/settings-search.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import { layout } from '#lib/layout.svelte.js';
	import PaneButton from './PaneButton.svelte';
	import PanePin from './PanePin.svelte';
	import SideLink from './SideLink.svelte';
	import SideList from './side/SideList.svelte';
	import SearchIcon from '@lucide/svelte/icons/search';
	import { Button } from '#lib/components/ui/button/index.js';
	import { palette } from '#lib/palette.svelte.js';

	const path = $derived(page.url.pathname);
	const view = $derived(viewOf(path));
	const own = $derived(layout.now.scope === 'side' && !shell.phone);
</script>

{#if view}
	<div class="flex h-11 shrink-0 items-center gap-1 pr-1.5 pl-4">
		<h2 class="min-w-0 truncate text-base font-semibold">{view.label}</h2>
		<span class="flex-1"></span>
		{#if own}
			<Button
				variant="ghost"
				size="icon-sm"
				aria-label="Search everything (Ctrl k)"
				title="Search everything (Ctrl k)"
				onclick={() => palette.show()}><SearchIcon /></Button
			>
		{/if}
		{#if own}<PanePin /><PaneButton />{/if}
	</div>
	<nav class="min-h-0 flex-1 overflow-y-auto px-2 pb-2" aria-label={view.label}>
		{#if view.id === 'settings' && shell.docked}
			<SearchBox bind:value={settingsSearch.query} hint="Find a setting" class="mb-1 w-full" />
		{/if}
		{#each view.groups as group, i (i)}
			{#if group.label}
				<h3 class="px-2.5 pt-3 pb-1 text-xs text-muted-foreground">{group.label}</h3>
			{:else if i > 0}
				<hr class="my-1.5 border-sidebar-border" />
			{/if}
			{#each group.items.filter(isOffered) as item (item.href)}
				<SideLink
					href={rangeState.carry(item.href)}
					label={item.label}
					icon={item.icon}
					active={item.match(path) && !(view.id === 'settings' && settingsSearch.query)}
					wants={item.wants?.()}
					onclick={() => (settingsSearch.query = '')}
				/>
			{/each}
		{/each}
	</nav>
{:else}
	<SideList />
{/if}
