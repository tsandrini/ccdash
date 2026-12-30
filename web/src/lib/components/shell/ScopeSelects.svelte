<script lang="ts">
	// What every list in ccdash is narrowed to: the workspaces, and the
	// machine. Two selects that always stand together and at the same place,
	// on every page; each is marked while it narrows.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { cn } from '#lib/utils.js';

	let {
		fill = false,
		only = false
	}: {
		/** They share the width there is. */
		fill?: boolean;
		/** Just what narrows: nothing while everything is shown. */
		only?: boolean;
	} = $props();

	const current = $derived(scope.current);
	const wsLabel = $derived(
		!current.ws.length
			? 'All workspaces'
			: current.ws.length === 1
				? live.wsName(current.ws[0])
				: `${current.ws.length} workspaces`
	);
	const hostLabel = $derived(current.host ? live.hostLabel(current.host) : 'All hosts');

	function toggle(name: string, on: boolean) {
		const rest = current.ws.filter((n) => n !== name);
		scope.set({ ws: on ? live.workspaces.filter((n) => n === name || rest.includes(n)) : rest });
	}
	const look = (narrows: boolean) =>
		cn(
			'flex h-7 max-w-44 min-w-0 items-center gap-1 rounded-md px-2 text-[0.8125rem] outline-none hover:bg-sidebar-foreground/8 focus-visible:ring-2 focus-visible:ring-ring/50 data-[state=open]:bg-sidebar-foreground/8',
			narrows ? 'font-medium text-sidebar-foreground' : 'text-sidebar-foreground/70'
		);
</script>

<div
	class={cn('flex min-w-0 items-center gap-0.5', fill && 'flex-1')}
	role="group"
	aria-label="What every list shows"
	data-testid="scope"
>
	{#if (live.workspaces.length && !only) || current.ws.length}
		<DropdownMenu.Root>
			<DropdownMenu.Trigger>
				{#snippet child({ props })}
					<button
						{...props}
						type="button"
						class={look(current.ws.length > 0)}
						title={current.ws.length
							? `Every list shows ${current.ws.map((n) => live.wsName(n)).join(', ')}`
							: 'Every list shows all workspaces'}
					>
						{#if current.ws.length}<i class="size-1.5 shrink-0 rounded-full bg-working"></i>{/if}
						<span class="truncate">{wsLabel}</span>
						<ChevronDownIcon class="size-3 shrink-0 opacity-60" />
					</button>
				{/snippet}
			</DropdownMenu.Trigger>
			<DropdownMenu.Content align="start" class="min-w-52">
				<DropdownMenu.CheckboxItem
					checked={!current.ws.length}
					onCheckedChange={() => scope.set({ ws: [] })}>All workspaces</DropdownMenu.CheckboxItem
				>
				<DropdownMenu.Separator />
				{#each live.workspaces as name (name)}
					<DropdownMenu.CheckboxItem
						checked={current.ws.includes(name)}
						closeOnSelect={false}
						onCheckedChange={(on) => toggle(name, on)}
						>{live.wsName(name)}</DropdownMenu.CheckboxItem
					>
				{/each}
			</DropdownMenu.Content>
		</DropdownMenu.Root>
	{/if}
	{#if (live.multiHost && !only) || current.host}
		<DropdownMenu.Root>
			<DropdownMenu.Trigger>
				{#snippet child({ props })}
					<button
						{...props}
						type="button"
						class={look(current.host !== '')}
						title={current.host ? `Every list shows ${hostLabel}` : 'Every list shows all hosts'}
					>
						{#if current.host}<i class="size-1.5 shrink-0 rounded-full bg-working"></i>{/if}
						<span class="truncate">{hostLabel}</span>
						<ChevronDownIcon class="size-3 shrink-0 opacity-60" />
					</button>
				{/snippet}
			</DropdownMenu.Trigger>
			<DropdownMenu.Content align="start" class="min-w-44">
				<DropdownMenu.RadioGroup value={current.host} onValueChange={(host) => scope.set({ host })}>
					<DropdownMenu.RadioItem value="">All hosts</DropdownMenu.RadioItem>
					{#each live.hosts as h (h.name)}
						<DropdownMenu.RadioItem value={h.name}>{live.hostLabel(h.name)}</DropdownMenu.RadioItem>
					{/each}
				</DropdownMenu.RadioGroup>
			</DropdownMenu.Content>
		</DropdownMenu.Root>
	{/if}
</div>
