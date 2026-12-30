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
	import ScopeSelects from './ScopeSelects.svelte';
	import SideLink from './SideLink.svelte';
	import SideList from './side/SideList.svelte';

	const path = $derived(page.url.pathname);
	const view = $derived(viewOf(path));
</script>

{#if layout.now.scope === 'side' && !shell.phone}
	<div class="flex h-12 shrink-0 items-center gap-1 pr-1.5 pl-2" data-testid="pane-top">
		<ScopeSelects fill />
		<PaneButton />
	</div>
{/if}
{#if view}
	<h2
		class="flex shrink-0 items-center px-4 text-base font-semibold {layout.now.scope === 'side'
			? 'h-9'
			: 'h-12'}"
	>
		{view.label}
	</h2>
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
