<script lang="ts">
	// The phone's scope: one button in the bar in the place of the rail's
	// tiles, marked while it narrows, and a sheet to pick the workspaces and
	// the machines in.
	import ListFilterIcon from '@lucide/svelte/icons/list-filter';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import ScopePanel from './ScopePanel.svelte';

	let open = $state(false);
</script>

{#if live.workspaces.length > 1 || live.multiHost || scope.narrowed || open}
	<Button
		variant={scope.narrowed ? 'secondary' : 'ghost'}
		size="icon"
		class="relative"
		aria-label={scope.narrowed ? 'Scope: narrowed' : 'Scope: everything'}
		onclick={() => (open = true)}
	>
		<ListFilterIcon />
		{#if scope.narrowed}
			<i class="absolute top-1 right-1 size-2 rounded-full bg-working ring-2 ring-background"></i>
		{/if}
	</Button>
	<Sheet.Root bind:open>
		<Sheet.Content
			side="bottom"
			class="max-h-[80dvh] gap-0 overflow-y-auto rounded-t-2xl p-0 pb-[max(0.75rem,env(safe-area-inset-bottom))]"
			showCloseButton={false}
			data-testid="scope-sheet"
		>
			<i class="mx-auto mt-2 h-1 w-9 shrink-0 rounded-full bg-foreground/15" aria-hidden="true"></i>
			<Sheet.Header class="min-h-11 flex-row items-center gap-2 px-5 pt-2 pb-1">
				<Sheet.Title class="flex-1">Every page shows</Sheet.Title>
				<Sheet.Description class="sr-only"
					>Which workspaces and machines every page shows</Sheet.Description
				>
				{#if scope.narrowed}
					<Button variant="ghost" size="sm" onclick={() => scope.reset()}>Show everything</Button>
				{/if}
			</Sheet.Header>
			<div class="px-2"><ScopePanel touch /></div>
		</Sheet.Content>
	</Sheet.Root>
{/if}
