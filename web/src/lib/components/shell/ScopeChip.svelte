<script lang="ts">
	// What every page is narrowed to. Beside a page's name it is there only
	// while something is hidden, with the way back to all of it; where the
	// rail has no tiles for it (`always`) it is what one picks with. A page
	// that machines change nothing on says the workspaces only (`only`).
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import FunnelIcon from '@lucide/svelte/icons/funnel';
	import XIcon from '@lucide/svelte/icons/x';
	import * as Popover from '#lib/components/ui/popover/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { scopeName, scopeNames, scopeWorkspaces } from '#lib/scope-name.js';
	import { cn } from '#lib/utils.js';
	import ScopePanel from './ScopePanel.svelte';

	let { always = false, only }: { always?: boolean; only?: 'ws' } = $props();

	const name = $derived(only ? scopeWorkspaces() : scopeName());
	const picks = $derived(always && (live.workspaces.length > 1 || live.multiHost));
	let open = $state(false);
</script>

{#if name || picks || open}
	<span
		class={cn(
			'inline-flex h-6 min-w-0 shrink-0 items-center rounded-full border text-xs',
			always && 'h-7',
			name && 'border-working/50 bg-working/12'
		)}
		data-testid="scope-chip"
	>
		<Popover.Root bind:open>
			<Popover.Trigger>
				{#snippet child({ props })}
					<button
						{...props}
						type="button"
						class={cn(
							'flex h-full min-w-0 items-center gap-1 rounded-l-full pr-1 pl-2 outline-none hover:bg-working/15 focus-visible:ring-2 focus-visible:ring-ring/50',
							!name && 'rounded-r-full pr-2'
						)}
						title={name
							? `Every page shows ${scopeNames()} only`
							: 'Every page shows all workspaces and machines'}
						><FunnelIcon class={cn('size-3', name ? 'text-working' : 'opacity-60')} /><span
							class="max-w-52 truncate">{name || 'Everything'}</span
						>{#if !name}<ChevronDownIcon class="size-3 opacity-60" />{/if}</button
					>
				{/snippet}
			</Popover.Trigger>
			<Popover.Content align="start" class="w-72 p-1.5"
				>{#if open}<ScopePanel />{/if}</Popover.Content
			>
		</Popover.Root>
		{#if name}
			<button
				type="button"
				class="flex h-full items-center rounded-r-full pr-1.5 pl-1 outline-none hover:bg-working/15 focus-visible:ring-2 focus-visible:ring-ring/50"
				aria-label="Show everything again"
				title="Show everything again"
				onclick={() => scope.reset()}><XIcon class="size-3" /></button
			>
		{/if}
	</span>
{/if}
