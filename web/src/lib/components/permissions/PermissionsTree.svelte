<!-- Ported from the author's own ACL module. -->
<script lang="ts">
	// The picker's tree: a row per part of a code, a box on every row. A
	// branch's box stands for everything under it: checked, empty or in
	// between, and a click takes what can be picked of it. While a search
	// is on, only the branches with a match are shown, all open.
	//
	// A plain list and no `role="tree"`: every box is a stop for Tab, as
	// in any form, where a tree would want the arrow keys.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import LockIcon from '@lucide/svelte/icons/lock';
	import { offFor } from '#lib/access.js';
	import type { Permission } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import type { PermissionInfo } from '#lib/permissions.js';
	import {
		boxState,
		buildPermissionTree,
		selectionDiff,
		type PermissionTreeNode
	} from '#lib/permissions/groups.js';
	import { spoken } from '#lib/permissions/hints.js';
	import { cn } from '#lib/utils.js';
	import HintBadge from './HintBadge.svelte';
	import SelectionDiff from './SelectionDiff.svelte';
	import type { ViewProps } from './view.js';

	let {
		permissions,
		selected,
		initial,
		matches,
		words,
		disabled,
		why,
		isOpen,
		onfold,
		ontoggle
	}: ViewProps = $props();

	const uid = $props.id();
	type Node = PermissionTreeNode<PermissionInfo>;

	const tree = $derived(buildPermissionTree(permissions));
	const searching = $derived(words.length > 0);
	const locked = (code: Permission) => why([code]) !== undefined;

	const hasMatch = (node: Node) => !searching || node.codes.some((code) => matches.has(code));
	const open = (node: Node) => (searching ? hasMatch(node) : isOpen(node.path));

	const visible = $derived.by(() => {
		const out: Node[] = [];
		const walk = (nodes: Node[]) => {
			for (const node of nodes) {
				if (!hasMatch(node)) continue;
				out.push(node);
				if (node.children.length && open(node)) walk(node.children);
			}
		};
		walk(tree);
		return out;
	});
</script>

{#if visible.length === 0}
	<p class="py-4 text-center text-sm text-muted-foreground">No permission matches the search.</p>
{:else}
	<ul class="grid" data-testid="grant-tree">
		{#each visible as node (node.path)}
			{@const branch = node.children.length > 0}
			{@const box = boxState(node.codes, selected, locked)}
			{@const shut = box.open.length === 0 ? why(node.codes) : undefined}
			{@const id = `${uid}-${node.path}`}
			<li
				class={cn(
					'flex items-start gap-1 rounded-md py-1 pe-2',
					node.depth === 0 && 'mt-1 border-t pt-2 first:mt-0 first:border-t-0',
					node.depth > 0 && 'hover:bg-muted/40'
				)}
			>
				{#each { length: node.depth }, d (d)}
					<span class="ms-2 w-4 shrink-0 self-stretch border-s border-dashed border-border"></span>
				{/each}
				{#if branch}
					<!-- NOTE: a search shows every branch it found open -->
					<button
						type="button"
						class="flex size-5 shrink-0 items-center justify-center rounded-sm text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-40"
						aria-expanded={open(node)}
						aria-label={open(node) ? `Collapse ${node.path}` : `Expand ${node.path}`}
						disabled={searching}
						onclick={() => onfold(node.path)}
					>
						{#if open(node)}
							<ChevronDownIcon class="size-4" />
						{:else}
							<ChevronRightIcon class="size-4" />
						{/if}
					</button>
				{:else}
					<span class="size-5 shrink-0"></span>
				{/if}
				<Checkbox
					{id}
					checked={box.checked}
					indeterminate={box.indeterminate}
					class="mt-0.5"
					aria-label={node.permission
						? spoken(node.permission)
						: `Everything on ${node.path}: ${box.picked} of ${node.codes.length} picked`}
					data-code={node.permission?.code}
					{disabled}
					onCheckedChange={() => ontoggle(box.open, !box.checked)}
					{...offFor(shut)}
				/>
				<label
					for={id}
					class={cn(
						'flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-0.5',
						shut && 'cursor-not-allowed opacity-60'
					)}
					title={shut}
				>
					<code
						class={cn(
							'rounded-md bg-muted px-1.5 py-px font-mono text-xs text-foreground',
							branch && 'font-medium'
						)}><Highlight text={node.segment} {words} /></code
					>
					{#if shut}<LockIcon
							class="size-3 shrink-0 text-muted-foreground"
							aria-hidden="true"
						/>{/if}
					{#if branch}
						<span class="text-xs text-muted-foreground tabular-nums">
							{box.picked}/{node.codes.length}
						</span>
					{/if}
					{#if initial}
						<SelectionDiff diff={selectionDiff(node.codes, initial, selected)} />
					{/if}
					{#if node.permission}
						<HintBadge hint={node.permission.hint} />
						<span class="min-w-0 text-xs break-words text-muted-foreground">
							<Highlight text={node.permission.description} {words} />
						</span>
					{/if}
				</label>
			</li>
		{/each}
	</ul>
{/if}
