<script lang="ts">
	// Which workspaces and machines every page shows, at the top of the rail:
	// the workspaces as tiles, a picked one alone and large. Nothing where
	// there is nothing to pick from.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import ComputerIcon from '@lucide/svelte/icons/computer';
	import * as Popover from '#lib/components/ui/popover/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { scopeHosts, scopeNames, scopeWorkspaces } from '#lib/scope-name.js';
	import { cn } from '#lib/utils.js';
	import ScopePanel from './ScopePanel.svelte';
	import WsTile from './WsTile.svelte';

	let open = $state(false);
	const current = $derived(scope.current);
	const ws = $derived(scopeWorkspaces());
	const hosts = $derived(scopeHosts());
	const picks = $derived(live.workspaces.length > 1 || live.multiHost || scope.narrowed || open);
	const tiles = $derived(current.ws.length ? current.ws : live.workspaces);
	const title = $derived(
		`Workspaces and machines: every page shows ${scope.narrowed ? `${scopeNames()} only` : 'all of them'}`
	);
</script>

{#if !picks}
	<span class="h-2 shrink-0"></span>
{:else}
	<Popover.Root bind:open>
		<Popover.Trigger>
			{#snippet child({ props })}
				<button
					{...props}
					type="button"
					class="mt-1.5 mb-1.5 flex w-full shrink-0 flex-col items-center gap-1 rounded-lg py-1 text-[10px] leading-none text-sidebar-foreground/80 outline-none hover:bg-sidebar-foreground/6 hover:text-sidebar-foreground focus-visible:ring-2 focus-visible:ring-ring/50 data-[state=open]:bg-sidebar-foreground/8"
					{title}
					aria-label={title}
					data-testid="scope-button"
				>
					<span class="relative">
						{#if tiles.length === 1}
							<WsTile id={tiles[0]} letters={2} class="size-10 rounded-xl text-sm" />
						{:else}
							<span
								class={cn(
									'grid size-10 grid-cols-2 place-content-center place-items-center gap-[3px] rounded-xl border p-[3px]',
									ws
										? 'border-working bg-working/15'
										: 'border-sidebar-foreground/15 bg-sidebar-foreground/6'
								)}
							>
								{#each tiles.slice(0, tiles.length > 4 ? 3 : 4) as id (id)}<WsTile
										{id}
										class="size-[15px] text-[9px]"
									/>{/each}
								{#if tiles.length > 4}<span class="text-[9px]">+{tiles.length - 3}</span>{/if}
							</span>
						{/if}
						{#if hosts}<span
								class="absolute -right-1.5 -bottom-1 flex size-[18px] items-center justify-center rounded-full bg-working text-[10px] font-semibold text-white ring-2 ring-sidebar"
								>{#if current.hosts.length > 1}{current.hosts.length}{:else}<ComputerIcon
										class="size-2.5"
									/>{/if}</span
							>{/if}
					</span>
					<span class="flex max-w-full items-center gap-px"
						><span class="truncate"
							>{current.ws.length > 1
								? `${current.ws.length} of ${live.workspaces.length}`
								: ws || hosts || 'All'}</span
						><ChevronDownIcon class="size-2.5 shrink-0 opacity-70" /></span
					>
					{#if ws && hosts}<span class="max-w-full truncate opacity-75">{hosts}</span>{/if}
				</button>
			{/snippet}
		</Popover.Trigger>
		<Popover.Content align="start" side="right" class="w-72 p-1.5">
			{#if open}<ScopePanel />{/if}
		</Popover.Content>
	</Popover.Root>
{/if}
