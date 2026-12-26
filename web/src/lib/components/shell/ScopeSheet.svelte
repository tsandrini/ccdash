<script lang="ts">
	// The phone's scope: one button in the bar in the place of a row of
	// chips, filled while it narrows, and a sheet to pick the workspaces
	// and the machine in.
	import CheckIcon from '@lucide/svelte/icons/check';
	import ListFilterIcon from '@lucide/svelte/icons/list-filter';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';

	let open = $state(false);
	const current = $derived(scope.current);
	const narrowed = $derived(current.ws.length > 0 || current.host !== '');

	function toggleWs(name: string) {
		const on = !current.ws.includes(name);
		scope.set({
			ws: live.workspaces.filter((n) => (n === name ? on : current.ws.includes(n)))
		});
	}
</script>

{#snippet row(label: string, on: boolean, pick: () => void)}
	<button
		type="button"
		aria-pressed={on}
		class="flex min-h-11 items-center gap-2 rounded-lg px-3 text-left text-sm active:bg-accent {on
			? 'font-medium'
			: 'text-muted-foreground'}"
		onclick={pick}
	>
		<span class="min-w-0 flex-1 truncate">{label}</span>
		{#if on}<CheckIcon class="size-4" />{/if}
	</button>
{/snippet}

{#if live.workspaces.length || live.multiHost || narrowed}
	<Button
		variant={narrowed ? 'secondary' : 'ghost'}
		size="icon"
		class="relative"
		aria-label={narrowed ? 'Scope: narrowed' : 'Scope: everything'}
		onclick={() => (open = true)}
	>
		<ListFilterIcon />
		{#if narrowed}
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
			<Sheet.Header class="flex-row items-center gap-2 px-5 pt-3 pb-1">
				<Sheet.Title class="flex-1">Show</Sheet.Title>
				<Sheet.Description class="sr-only"
					>Which workspaces and machine every page shows</Sheet.Description
				>
				{#if narrowed}
					<Button variant="ghost" size="sm" onclick={() => scope.set({ ws: [], host: '' })}
						>Everything</Button
					>
				{/if}
			</Sheet.Header>
			<div class="flex flex-col px-2">
				<h3 class="px-3 pt-2 pb-1 text-xs text-muted-foreground">Workspaces</h3>
				{@render row('All', !current.ws.length, () => scope.set({ ws: [] }))}
				{#each live.workspaces as name (name)}
					{@render row(live.wsName(name), current.ws.includes(name), () => toggleWs(name))}
				{/each}
				{#if live.multiHost || current.host}
					<h3 class="px-3 pt-3 pb-1 text-xs text-muted-foreground">Machine</h3>
					{@render row('All', !current.host, () => scope.set({ host: '' }))}
					{#each live.hosts as h (h.name)}
						{@render row(live.hostLabel(h.name), current.host === h.name, () =>
							scope.set({ host: h.name })
						)}
					{/each}
				{/if}
			</div>
		</Sheet.Content>
	</Sheet.Root>
{/if}
