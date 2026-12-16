<!-- Ported from the author's own ACL module. -->
<script lang="ts">
	// Permissions to read, nothing to pick: grouped by resource, each group
	// folding, with a search once there is enough to search. What a token
	// holds is shown with it.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import SearchIcon from '@lucide/svelte/icons/search';
	import { SvelteSet } from 'svelte/reactivity';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import { Input } from '#lib/components/ui/input/index.js';
	import { folded, hasWords, searchWords } from '#lib/match.js';
	import type { PermissionInfo } from '#lib/permissions.js';
	import { groupByScope, matchPermissions } from '#lib/permissions/groups.js';
	import HintBadge from './HintBadge.svelte';
	import PermissionCode from './PermissionCode.svelte';

	let {
		permissions,
		emptyText = 'No permission.',
		searchThreshold = 5
	}: {
		/** The permissions to list, in the order they are shown. */
		permissions: readonly PermissionInfo[];
		/** What is said for an empty list. */
		emptyText?: string;
		/** The search is offered for more permissions than this. */
		searchThreshold?: number;
	} = $props();

	let query = $state('');
	/** The groups folded away, by their scope. */
	const shut = new SvelteSet<string>();

	const words = $derived(searchWords(query));
	const groups = $derived.by(() => {
		const found = matchPermissions(permissions, (text) => hasWords(folded(text), words));
		return groupByScope(permissions.filter((p) => found.has(p.code)));
	});

	function fold(scope: string) {
		if (!shut.delete(scope)) shut.add(scope);
	}
</script>

{#if permissions.length === 0}
	<p class="py-2 text-sm text-muted-foreground">{emptyText}</p>
{:else}
	<div class="grid gap-2" data-testid="grant-list">
		{#if permissions.length > searchThreshold}
			<div class="relative sm:max-w-xs">
				<SearchIcon
					class="pointer-events-none absolute start-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground"
				/>
				<!-- NOTE: Escape empties the search first, and only then is the dialog's to close it -->
				<Input
					type="search"
					class="ps-8"
					placeholder="Search these permissions"
					aria-label="Search these permissions"
					autocomplete="off"
					spellcheck={false}
					bind:value={query}
					onkeydown={(e) => {
						if (e.key !== 'Escape' || !query) return;
						e.stopPropagation();
						e.preventDefault();
						query = '';
					}}
				/>
			</div>
		{/if}
		{#if groups.length === 0}
			<p class="py-2 text-sm text-muted-foreground" role="status">
				No permission matches the search.
			</p>
		{/if}
		{#each groups as group (group.scope)}
			{@const open = !shut.has(group.scope)}
			<div>
				<button
					type="button"
					class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-start outline-none hover:bg-muted/50 focus-visible:ring-2 focus-visible:ring-ring"
					aria-expanded={open}
					onclick={() => fold(group.scope)}
				>
					{#if open}
						<ChevronDownIcon class="size-4 shrink-0 text-muted-foreground" />
					{:else}
						<ChevronRightIcon class="size-4 shrink-0 text-muted-foreground" />
					{/if}
					<span class="truncate font-mono text-sm font-medium">{group.scope}</span>
					<span class="text-xs text-muted-foreground tabular-nums">
						({group.permissions.length})
					</span>
				</button>
				{#if open}
					<ul class="ms-4 grid gap-0.5 border-s ps-3">
						{#each group.permissions as permission (permission.code)}
							<li class="flex flex-wrap items-center gap-x-2 gap-y-0.5 rounded-md px-2 py-1">
								<PermissionCode code={permission.code} {words} />
								<HintBadge hint={permission.hint} />
								<span class="min-w-0 text-sm break-words text-muted-foreground">
									<Highlight text={permission.description} {words} />
								</span>
							</li>
						{/each}
					</ul>
				{/if}
			</div>
		{/each}
	</div>
{/if}
