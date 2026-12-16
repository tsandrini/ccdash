<!-- Ported from the author's own ACL module. -->
<script lang="ts">
	// The picker's grouped view: a card per resource that folds, with
	// "Select all" and "Deselect all" (they take what can be picked of the
	// resource) and a row with a box per permission. While a search is on,
	// a card without a match dims and folds, and the others show what was
	// found.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import LockIcon from '@lucide/svelte/icons/lock';
	import { offFor } from '#lib/access.js';
	import type { Permission } from '#lib/api/types.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import type { PermissionInfo } from '#lib/permissions.js';
	import {
		boxState,
		groupPermissions,
		selectionDiff,
		type PermissionGroup,
		type PermissionSubGroup
	} from '#lib/permissions/groups.js';
	import { spoken } from '#lib/permissions/hints.js';
	import { cn } from '#lib/utils.js';
	import HintBadge from './HintBadge.svelte';
	import PermissionCode from './PermissionCode.svelte';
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

	const groups = $derived(groupPermissions(permissions));
	const searching = $derived(words.length > 0);
	const locked = (code: Permission) => why([code]) !== undefined;

	const codes = (list: readonly PermissionInfo[]) => list.map((p) => p.code);
	const hasMatch = (of: PermissionGroup<PermissionInfo> | PermissionSubGroup<PermissionInfo>) =>
		!searching || of.permissions.some((p) => matches.has(p.code));
	const open = (group: PermissionGroup<PermissionInfo>) =>
		searching ? hasMatch(group) : isOpen(group.namespace);
</script>

<!-- "Select all" and "Deselect all" over some permissions, named for a screen reader by what they are of. -->
{#snippet both(of: string, list: readonly PermissionInfo[], link: boolean)}
	{@const box = boxState(codes(list), selected, locked)}
	{@const shut = box.open.length === 0 ? why(codes(list)) : undefined}
	<Button
		variant={link ? 'link' : 'ghost'}
		size="xs"
		class={link ? 'h-5 px-1' : ''}
		aria-label="Select all of {of}"
		disabled={disabled || box.checked}
		onclick={() => ontoggle(box.open, true)}
		{...offFor(shut)}
	>
		Select all
	</Button>
	<Button
		variant={link ? 'link' : 'ghost'}
		size="xs"
		class={link ? 'h-5 px-1' : ''}
		aria-label="Deselect all of {of}"
		disabled={disabled || !box.open.some((code) => selected.has(code))}
		onclick={() => ontoggle(box.open, false)}
	>
		Deselect all
	</Button>
{/snippet}

<div class="grid gap-3" data-testid="grant-groups">
	{#if searching && matches.size === 0}
		<p class="py-2 text-center text-sm text-muted-foreground">No permission matches the search.</p>
	{/if}
	{#each groups as group (group.namespace)}
		{@const shown = open(group)}
		{@const picked = group.permissions.filter((p) => selected.has(p.code)).length}
		<section
			class={cn(
				'rounded-lg border bg-card transition-opacity',
				searching && !hasMatch(group) && 'opacity-40'
			)}
		>
			<header class="flex flex-wrap items-center gap-2 px-3 py-2">
				<!-- NOTE: a search shows every card it found open -->
				<button
					type="button"
					class="flex min-w-0 items-center gap-2 rounded-sm text-start outline-none focus-visible:ring-2 focus-visible:ring-ring"
					aria-expanded={shown}
					disabled={searching}
					onclick={() => onfold(group.namespace)}
				>
					{#if shown}
						<ChevronDownIcon class="size-4 shrink-0 text-muted-foreground" />
					{:else}
						<ChevronRightIcon class="size-4 shrink-0 text-muted-foreground" />
					{/if}
					<span class="truncate font-mono text-sm font-semibold">{group.namespace}</span>
					<span class="text-sm text-muted-foreground tabular-nums">
						<span aria-hidden="true">{picked}/{group.permissions.length}</span>
						<span class="sr-only">{picked} of {group.permissions.length} picked</span>
					</span>
					{#if initial}
						<SelectionDiff diff={selectionDiff(codes(group.permissions), initial, selected)} />
					{/if}
				</button>
				{#if shown}
					<div class="ms-auto flex items-center gap-1">
						{@render both(group.namespace, group.permissions, false)}
					</div>
				{/if}
			</header>
			{#if shown}
				<div class="border-t px-3 pb-1">
					{#each group.subGroups as sub (sub.subNamespace ?? '')}
						{#if hasMatch(sub)}
							{#if sub.subNamespace !== null}
								{@const of = `${group.namespace}:${sub.subNamespace}`}
								{@const subPicked = sub.permissions.filter((p) => selected.has(p.code)).length}
								<div
									class="mt-3 flex flex-wrap items-center gap-2 border-b border-dashed pb-1 text-xs"
								>
									<span class="font-mono font-semibold text-muted-foreground">
										{sub.subNamespace}
									</span>
									<span class="text-muted-foreground tabular-nums">
										{subPicked}/{sub.permissions.length}
									</span>
									{#if initial}
										<SelectionDiff
											diff={selectionDiff(codes(sub.permissions), initial, selected)}
										/>
									{/if}
									<span class="ms-auto flex items-center gap-1">
										{@render both(of, sub.permissions, true)}
									</span>
								</div>
							{/if}
							<ul class={cn('grid', sub.subNamespace !== null && 'ms-1 border-s-2 ps-3')}>
								{#each sub.permissions as permission (permission.code)}
									{#if !searching || matches.has(permission.code)}
										{@const id = `${uid}-${permission.code}`}
										{@const shut = why([permission.code])}
										<li class="flex items-start gap-3 border-b py-2 last:border-b-0">
											<Checkbox
												{id}
												checked={selected.has(permission.code)}
												class="mt-0.5"
												aria-label={spoken(permission)}
												data-code={permission.code}
												{disabled}
												onCheckedChange={(checked) => ontoggle([permission.code], checked === true)}
												{...offFor(shut)}
											/>
											<label
												for={id}
												class={cn(
													'grid min-w-0 flex-1 gap-0.5',
													shut && 'cursor-not-allowed opacity-60'
												)}
												title={shut}
											>
												<span class="flex flex-wrap items-center gap-1.5">
													<PermissionCode code={permission.code} {words} />
													{#if shut}
														<LockIcon
															class="size-3 shrink-0 text-muted-foreground"
															aria-hidden="true"
														/>
													{/if}
													<HintBadge hint={permission.hint} />
													{#if initial}
														<SelectionDiff
															diff={selectionDiff([permission.code], initial, selected)}
														/>
													{/if}
												</span>
												<span class="text-sm break-words text-muted-foreground">
													<Highlight text={permission.description} {words} />
												</span>
											</label>
										</li>
									{/if}
								{/each}
							</ul>
						{/if}
					{/each}
				</div>
			{/if}
		</section>
	{/each}
</div>
