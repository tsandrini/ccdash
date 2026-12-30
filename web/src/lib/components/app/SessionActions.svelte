<script lang="ts">
	// A session's actions (#lib/actions): those in `pin` as buttons in that
	// order, the others behind an Actions menu, `omit`ted ones nowhere. A
	// menu with nothing beside it ("…" on a card) is the session's context
	// menu, too. What they ask and what came of them is said by
	// the shell (`SessionDialogs`, `Told`).
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import SlidersIcon from '@lucide/svelte/icons/sliders-horizontal';
	import { ACTIONS, type ActionId } from '#lib/actions.js';
	import type { Session } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { layout } from '#lib/layout.svelte.js';
	import { filled, type MenuItem } from '#lib/menu.js';
	import { acts } from '#lib/session-acts.svelte.js';
	import { sessionItems, sessionMenu } from '#lib/session-menu.js';
	import MenuItems from './MenuItems.svelte';
	import MoreButton from './MoreButton.svelte';

	let {
		session: s,
		pin = [],
		omit = [],
		labelled = false,
		page = false
	}: {
		session: Session;
		pin?: ActionId[];
		omit?: ActionId[];
		/** The menu's trigger reads "Actions" rather than "…". */
		labelled?: boolean;
		/** On the session's own page: how that is laid out is in the menu too. */
		page?: boolean;
	} = $props();
	const LAYOUT: MenuItem = {
		id: 'layout',
		label: 'Layout…',
		icon: SlidersIcon,
		run: () => (layout.open = true)
	};

	const pinned = $derived(
		pin.flatMap((id) => ACTIONS.filter((a) => a.id === id && a.offered(s) && !a.blocked?.(s)))
	);
	const alone = $derived(!labelled && !pin.length && !omit.length);
	const groups = $derived(
		filled([...sessionItems(s, [...omit, ...pinned.map((a) => a.id)]), page ? [LAYOUT] : []])
	);
</script>

{#if alone}
	<MoreButton label="Session actions" menu={() => sessionMenu(s)} />
{:else if pinned.length || groups.length}
	<span class="flex flex-wrap items-center gap-1.5">
		{#each pinned as a (a.id)}
			<Button
				variant={a.id === 'resolve' || a.id === 'continue' ? 'default' : 'outline'}
				size="xs"
				disabled={!a.opens && acts.busy(s.id)}
				needs={a.needs}
				onclick={() => acts.start(a, s)}
			>
				<a.icon />
				{a.label(s)}
			</Button>
		{/each}
		{#if groups.length}
			<DropdownMenu.Root>
				<DropdownMenu.Trigger>
					{#snippet child({ props })}
						{#if labelled || pinned.length}
							<Button variant="outline" size="xs" aria-label="Session actions" {...props}>
								{#if labelled}Actions <ChevronDownIcon />{:else}<EllipsisIcon />{/if}
							</Button>
						{:else}
							<Button variant="ghost" size="icon-xs" aria-label="Session actions" {...props}>
								<EllipsisIcon />
							</Button>
						{/if}
					{/snippet}
				</DropdownMenu.Trigger>
				<DropdownMenu.Content align="end" class="w-auto max-w-72">
					<MenuItems {groups} />
				</DropdownMenu.Content>
			</DropdownMenu.Root>
		{/if}
	</span>
{/if}
