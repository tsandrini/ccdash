<!-- Ported from the author's own ACL module. -->
<script lang="ts">
	// Picks a set of permissions. Two views over the one selection: a tree
	// (a level per part of a code, a box on a resource for everything on
	// it) and cards per resource with "Select all". One search finds in
	// both, by code and by description; `initial` (what is saved) turns on
	// the `+N −M` marks on every group and row.
	//
	// A permission the caller does not hold itself (`held`) is shown and
	// cannot be picked: the hub would refuse the grant, and says why in
	// the same words. A box over a resource then takes what the caller
	// holds of it.
	//
	// The selection is the caller's: the picker says what it would be
	// after a click (`onpick`) and draws what it is given.
	import FoldVerticalIcon from '@lucide/svelte/icons/fold-vertical';
	import LockIcon from '@lucide/svelte/icons/lock';
	import SearchIcon from '@lucide/svelte/icons/search';
	import UnfoldVerticalIcon from '@lucide/svelte/icons/unfold-vertical';
	import { SvelteSet } from 'svelte/reactivity';
	import type { Hint, Permission } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import * as Tabs from '#lib/components/ui/tabs/index.js';
	import { folded, hasWords, searchWords } from '#lib/match.js';
	import { PERMISSIONS, type PermissionInfo } from '#lib/permissions.js';
	import { lacking, whyNotGrant } from '#lib/permissions/grant.js';
	import {
		buildPermissionTree,
		matchPermissions,
		selectionDiff,
		toggled,
		walkTree
	} from '#lib/permissions/groups.js';
	import { hintWords } from '#lib/permissions/hints.js';
	import { cn } from '#lib/utils.js';
	import HintBadge from './HintBadge.svelte';
	import PermissionsGrouped from './PermissionsGrouped.svelte';
	import PermissionsTree from './PermissionsTree.svelte';
	import SelectionDiff from './SelectionDiff.svelte';

	let {
		permissions = PERMISSIONS,
		selected,
		initial = null,
		held = null,
		who = 'This device',
		disabled = false,
		view = $bindable('tree'),
		onpick
	}: {
		/** The catalogue, in the order it is shown; the hub's own unless given. */
		permissions?: readonly PermissionInfo[];
		/** What is picked. */
		selected: readonly Permission[];
		/** What is saved, for the `+N −M` marks; null for no marks. */
		initial?: readonly Permission[] | null;
		/** What the caller holds itself: nothing else can be picked. Null
		 * leaves every permission open. */
		held?: ReadonlySet<Permission> | null;
		/** "This key" or "This device", for the reason on a closed permission. */
		who?: string;
		/** Nothing can be changed. */
		disabled?: boolean;
		/** The view shown. */
		view?: 'tree' | 'grouped';
		/**
		 * A click changed the selection.
		 *
		 * @param codes - What is picked after it, in the catalogue's order.
		 */
		onpick: (codes: Permission[]) => void;
	} = $props();

	let query = $state('');
	/** The resources folded away, by their path; everything starts open. */
	const shut = new SvelteSet<string>();

	const selectedSet = $derived(new Set(selected));
	const initialSet = $derived(initial === null ? null : new Set(initial));
	const words = $derived(searchWords(query));
	const matches = $derived(matchPermissions(permissions, (text) => hasWords(folded(text), words)));
	const all = $derived(permissions.map((p) => p.code));
	const totalDiff = $derived(initialSet ? selectionDiff(all, initialSet, selectedSet) : null);
	const branches = $derived(
		[...walkTree(buildPermissionTree(permissions))]
			.filter((node) => node.children.length > 0)
			.map((node) => node.path)
	);
	/** How many permissions the caller cannot hand out. */
	const closed = $derived(held ? lacking(all, held).length : 0);
	const marks = $derived([
		...new Set(permissions.map((p) => p.hint).filter((hint): hint is Hint => !!hintWords(hint)))
	]);

	const why = (codes: readonly Permission[]) =>
		held ? whyNotGrant(who, lacking(codes, held)) : undefined;

	function toggle(codes: readonly Permission[], on: boolean) {
		if (disabled) return;
		// NOTE: whatever a view asks for: nothing the caller lacks is ever picked here
		const open = on ? codes.filter((code) => !why([code])) : codes;
		onpick(toggled(all, selected, open, on));
	}

	function fold(path: string) {
		if (!shut.delete(path)) shut.add(path);
	}

	function foldAll(on: boolean) {
		shut.clear();
		if (on) for (const path of branches) shut.add(path);
	}

	const viewProps = $derived({
		permissions,
		selected: selectedSet,
		initial: initialSet,
		matches,
		words,
		disabled,
		why,
		isOpen: (path: string) => !shut.has(path),
		onfold: fold,
		ontoggle: toggle
	});
</script>

<Tabs.Root
	value={view}
	onValueChange={(value) => (view = value === 'grouped' ? 'grouped' : 'tree')}
	class="gap-3"
	data-testid="grant-picker"
>
	<div class="flex flex-wrap items-center gap-2 border-b pb-3">
		<div class="relative min-w-36 flex-1 sm:max-w-sm">
			<SearchIcon
				class="pointer-events-none absolute start-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground"
			/>
			<!-- NOTE: Escape empties the search first, and only then is the dialog's to close it -->
			<Input
				type="search"
				class={cn('ps-8', words.length > 0 && 'pe-24')}
				placeholder="Search"
				aria-label="Search the permissions"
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
			<!-- NOTE: inside the field: the toolbar keeps one layout with a count and without -->
			<span
				class="pointer-events-none absolute end-9 top-1/2 -translate-y-1/2 text-xs text-muted-foreground"
				role="status"
			>
				{#if words.length}{matches.size} found{/if}
			</span>
		</div>
		<div class="ms-auto flex items-center gap-1">
			<!-- NOTE: a search shows what it found open, whatever is folded -->
			<Button
				variant="ghost"
				size="sm"
				aria-label="Expand all"
				disabled={words.length > 0}
				onclick={() => foldAll(false)}
			>
				<UnfoldVerticalIcon />
				<span class="hidden sm:inline">Expand all</span>
			</Button>
			<Button
				variant="ghost"
				size="sm"
				aria-label="Collapse all"
				disabled={words.length > 0}
				onclick={() => foldAll(true)}
			>
				<FoldVerticalIcon />
				<span class="hidden sm:inline">Collapse all</span>
			</Button>
			<Tabs.List class="ms-1" aria-label="View">
				<Tabs.Trigger value="tree">Tree</Tabs.Trigger>
				<Tabs.Trigger value="grouped">Grouped</Tabs.Trigger>
			</Tabs.List>
		</div>
	</div>

	<p class="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
		<span data-testid="grant-count">{selected.length} of {permissions.length} picked</span>
		<SelectionDiff diff={totalDiff} />
	</p>

	{#if closed}
		<p class="flex items-start gap-2 text-xs text-muted-foreground" data-testid="grant-closed">
			<LockIcon class="mt-0.5 size-3 shrink-0" aria-hidden="true" />
			<span>
				{who} holds {permissions.length - closed} of the {permissions.length} permissions and grants only
				those: the others are shown and cannot be picked.
			</span>
		</p>
	{/if}

	{#if marks.length}
		<ul class="grid gap-1 text-xs text-muted-foreground" aria-label="What the marks mean">
			{#each marks as hint (hint)}
				<li class="flex items-start gap-2">
					<HintBadge {hint} tip={false} />
					<span class="min-w-0">{hintWords(hint)?.meaning}</span>
				</li>
			{/each}
		</ul>
	{/if}

	{#if permissions.length === 0}
		<p class="py-4 text-center text-sm text-muted-foreground">There is no permission to pick.</p>
	{:else}
		<!-- NOTE: a panel is no stop for Tab here: the boxes in it are -->
		<Tabs.Content value="tree" tabindex={-1}>
			{#if view === 'tree'}<PermissionsTree {...viewProps} />{/if}
		</Tabs.Content>
		<Tabs.Content value="grouped" tabindex={-1}>
			{#if view === 'grouped'}<PermissionsGrouped {...viewProps} />{/if}
		</Tabs.Content>
	{/if}
</Tabs.Root>
