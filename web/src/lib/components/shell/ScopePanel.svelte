<script lang="ts">
	// What every page shows, picked in one place: the workspaces and the
	// machines, any number of each. A click anywhere on a line puts it in or
	// takes it out; "only" leaves it alone. It stays open for the next one.
	import CheckIcon from '@lucide/svelte/icons/check';
	import { onDestroy, type Snippet } from 'svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { scope, type Scope } from '#lib/scope.svelte.js';
	import { cn } from '#lib/utils.js';
	import WsTile from './WsTile.svelte';

	let {
		touch = false
	}: {
		/** Under a finger: higher lines, and no "only". */
		touch?: boolean;
	} = $props();

	const current = $derived(scope.current);
	const ticked = $derived(scope.picked);
	onDestroy(() => scope.settle());
	const open = $derived(live.list.filter((s) => s.activity !== 'gone'));
	const inWs = (id: string) =>
		open.filter(
			(s) => s.workspace === id && (!current.hosts.length || current.hosts.includes(s.host))
		).length;
	const onHost = (host: string) =>
		open.filter(
			(s) => s.host === host && (!current.ws.length || current.ws.includes(s.workspace ?? ''))
		).length;
</script>

{#snippet box(on: boolean)}
	<span
		class={cn(
			'flex shrink-0 items-center justify-center rounded border',
			touch ? 'size-5' : 'size-4',
			on ? 'border-working bg-working text-white' : 'border-foreground/25'
		)}
		>{#if on}<CheckIcon class="size-3" />{/if}</span
	>
{/snippet}

{#snippet line(label: string, on: boolean, pick: () => void, mark?: Snippet, n = 0)}
	<button
		type="button"
		role="checkbox"
		aria-checked={on}
		aria-label={label}
		class={cn(
			'flex w-full min-w-0 items-center gap-2 rounded-md px-2 text-left outline-none hover:bg-accent focus-visible:bg-accent',
			touch ? 'min-h-11 gap-3 px-3 text-[15px]' : 'py-1.5 text-sm',
			on && 'font-medium'
		)}
		onclick={pick}
	>
		{@render box(on)}
		{@render mark?.()}
		<span class="truncate">{label}</span>
		{#if n}<span
				class="ml-auto shrink-0 text-xs font-normal text-muted-foreground tabular-nums group-hover/line:invisible group-has-focus-visible/line:invisible group-data-[plain]/line:visible!"
				title="{n} open">{n}</span
			>{/if}
	</button>
{/snippet}

{#snippet one(kind: keyof Scope, name: string, label: string, n: number, mark: Snippet)}
	{@const picked = ticked[kind]}
	<!-- NOTE: with nothing picked a click on the line shows it alone already -->
	{@const alone = touch || !picked.length || (picked.length === 1 && picked[0] === name)}
	<div class="group/line relative" data-plain={alone || undefined}>
		{@render line(label, picked.includes(name), () => scope.toggle(kind, name), mark, n)}
		{#if !alone}
			<button
				type="button"
				class="absolute inset-y-0.5 right-1 rounded px-1.5 text-xs text-muted-foreground opacity-0 outline-none group-hover/line:opacity-100 group-has-focus-visible/line:opacity-100 hover:bg-background hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
				aria-label="Only {label}"
				title="Only {label}"
				onclick={() => scope.set({ [kind]: [name] })}>only</button
			>
		{/if}
	</div>
{/snippet}

<div class="flex flex-col gap-0.5" data-testid="scope-panel">
	{#if !touch}
		<h3 class="flex h-7 items-center justify-between px-2 text-xs text-muted-foreground">
			Every page shows
			{#if scope.narrowed}
				<button
					type="button"
					class="rounded px-1 text-foreground hover:underline"
					onclick={() => scope.reset()}>Show everything</button
				>
			{/if}
		</h3>
	{/if}
	<div class="flex flex-col gap-0.5" role="group" aria-label="Workspaces">
		{@render line('All workspaces', !current.ws.length, () => scope.set({ ws: [] }))}
		{#each live.workspaces as id (id)}
			{#snippet tile()}<WsTile
					{id}
					class={touch ? 'size-6 rounded-md text-xs' : 'size-4 text-[9px]'}
				/>{/snippet}
			{@render one('ws', id, live.wsName(id), inWs(id), tile)}
		{/each}
	</div>
	{#if live.multiHost || current.hosts.length}
		<hr class="my-1.5" />
		<div class="flex flex-col gap-0.5" role="group" aria-label="Machines">
			{@render line('All machines', !current.hosts.length, () => scope.set({ hosts: [] }))}
			{#each live.hosts as h (h.name)}
				{#snippet dot()}<span
						class="flex shrink-0 justify-center {touch ? 'w-6' : 'w-4'}"
						title={h.connected ? 'Connected' : 'Offline'}
						><i class="size-1.5 rounded-full {h.connected ? 'bg-your-turn' : 'bg-idle'}"></i></span
					>{/snippet}
				{@render one('hosts', h.name, h.name, onHost(h.name), dot)}
			{/each}
		</div>
	{/if}
</div>
