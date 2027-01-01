<script lang="ts">
	// Layout: every part of a session's page as a choice, seen at once
	// behind it, and presets that make all the choices; a mix can be kept
	// under a name of its own.
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import XIcon from '@lucide/svelte/icons/x';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { dock } from '#lib/dock.svelte.js';
	import { PLACE_NAMES, putDock } from '#lib/dock-move.svelte.js';
	import { GROUPS, layout, PRESETS, type Choices, type Preset } from '#lib/layout.svelte.js';
	import { DOCKS, type DockPlace } from '#lib/places.js';
	import { shell } from '#lib/shell.svelte.js';

	/** It stands beside the dock's strip. */
	let { beside }: { beside: boolean } = $props();

	let name = $state('');
	let naming = $state(false);
	let refused = $state<string | null>(null);
	const SHAPES = { wide: 'Wide', small: 'Small', upright: 'Upright' };
	const PANES = { stays: { says: 'Stay beside the page' }, over: { says: 'Slide over it' } };
	const DOCK = $derived(
		Object.fromEntries(
			DOCKS.filter((d) => d !== 'float' || layout.now.dock !== 'classic').map((d) => [
				d,
				{ says: PLACE_NAMES[d], why: shell.notThere(d) }
			])
		)
	);
	const presets = $derived([...PRESETS, ...layout.mine]);
</script>

<svelte:window
	onkeydown={(e) => {
		if (e.key !== 'Escape' || !layout.open || e.defaultPrevented) return;
		if ((e.target as HTMLElement | null)?.closest?.('input, textarea, .xterm')) return;
		layout.open = false;
	}}
/>

{#snippet sketch(l: Choices)}
	<svg viewBox="0 0 72 44" class="w-full rounded border bg-background" aria-hidden="true">
		<g class="fill-foreground/15">
			<rect x="0" y="0" width="6" height="44" />
			<rect x="7" y="0" width="13" height="44" class="fill-foreground/[0.07]" />
			{#if l.head === 'bar'}<rect x="23" y="2.5" width="18" height="2" class="fill-foreground/60" />
			{:else if l.head === 'line'}<rect
					x="23"
					y="7"
					width="18"
					height="2"
					class="fill-foreground/60"
				/>
			{:else}<rect x="23" y="7" width="22" height="2.5" class="fill-foreground/60" /><rect
					x="23"
					y="11"
					width="30"
					height="1.5"
				/>{/if}
			<rect x="21" y="5.5" width="51" height="0.4" />
			{#each [0, 1, 2, 3, 4, 5] as i (i)}
				{@const y = (l.head === 'classic' ? 17 : 12) + i * (l.density === 'compact' ? 3.6 : 4.6)}
				{@const room = l.dock === 'classic' ? 46 : 24}
				{@const w = (l.width === 'normal' ? 0.8 : 1) * room}
				{#if y < 34}<rect x={22 + (room - w) / 2} {y} width={w * (i % 3 ? 1 : 0.6)} height="1.4" />
					{#if l.steps === 'peek' && i % 2}<rect
							x={24 + (room - w) / 2}
							y={y + 1.9}
							width={w * 0.6}
							height="0.9"
							class="fill-foreground/[0.09]"
						/>{/if}{/if}
			{/each}
			{#if l.minimap === 'chat'}<rect
					x={l.dock === 'classic' ? 66 : 43}
					y="17"
					width="3.5"
					height="10"
					class="fill-foreground/30"
				/>{/if}
			<rect x="23" y="37" width={l.dock === 'classic' ? 45 : 23} height="4.5" rx="1" />
			{#if l.dock === 'follow'}<rect x="49" y="7" width="17" height="35" class="fill-working/50" />
			{:else if l.dock === 'stack'}{#each [7, 21, 27, 33] as y, i (y)}<rect
						x="49"
						{y}
						width="17"
						height={i ? 4.5 : 12.5}
						class={i ? 'fill-working/30' : 'fill-working/55'}
					/>{/each}{/if}
			{#if l.dock !== 'classic'}<rect x="68" y="6" width="4" height="38" />{/if}
		</g>
	</svg>
{/snippet}

{#snippet card(p: Preset)}
	<div class="group/preset relative">
		<button
			type="button"
			class="flex w-full flex-col gap-1.5 rounded-lg border p-1.5 text-left hover:bg-accent/40 {layout
				.preset?.name === p.name
				? 'border-foreground bg-accent/50'
				: ''}"
			title={p.about}
			onclick={() => layout.set($state.snapshot(p.layout) as Choices)}
		>
			{@render sketch(p.layout)}
			<span class="truncate px-0.5 text-xs font-medium">{p.name}</span>
		</button>
		{#if p.mine}<Button
				variant="ghost"
				size="icon-xs"
				class="absolute right-0.5 bottom-0.5 opacity-0 group-hover/preset:opacity-100 focus-visible:opacity-100"
				aria-label="Forget {p.name}"
				title="Forget {p.name}"
				onclick={() => layout.drop(p.name)}><Trash2Icon /></Button
			>{/if}
	</div>
{/snippet}

{#snippet row(
	name: string,
	options: Record<string, { says: string; why?: string }>,
	now: string,
	pick: (id: string) => void
)}
	<div class="flex items-start gap-2 py-1">
		<span class="w-32 shrink-0 pt-0.5 text-xs text-muted-foreground">{name}</span>
		<div class="flex min-w-0 flex-wrap gap-1">
			{#each Object.entries(options) as [id, { says, why }] (id)}
				<button
					type="button"
					class="rounded-md border px-2 py-0.5 text-xs disabled:opacity-40 {now === id
						? 'border-foreground bg-foreground text-background'
						: 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'}"
					aria-pressed={now === id}
					disabled={Boolean(why)}
					title={why}
					onclick={() => pick(id)}>{says}</button
				>
			{/each}
		</div>
	</div>
{/snippet}

{#if layout.open}
	<section
		class="soft-in fixed {beside
			? layout.now.names === 'names'
				? 'right-20'
				: 'right-12'
			: 'right-3'} bottom-3 z-50 flex max-h-[min(44rem,calc(100vh-4.5rem))] w-[min(40rem,calc(100vw-1rem))] flex-col rounded-xl border bg-popover text-sm text-popover-foreground shadow-2xl max-sm:right-2"
		aria-label="Layout"
		data-testid="layout"
	>
		<header class="flex items-center gap-2 border-b py-2 pr-2 pl-4">
			<h2 class="font-semibold">Layout</h2>
			<span class="text-xs text-muted-foreground">{layout.preset?.name ?? 'your mix'}</span>
			<span class="ml-auto flex items-center gap-1">
				{#if naming}
					<form
						class="flex items-center gap-1"
						onsubmit={(e) => {
							e.preventDefault();
							if (!name.trim()) return;
							refused = layout.save(name.trim());
							if (refused) return;
							naming = false;
							name = '';
						}}
					>
						<Input
							bind:value={name}
							maxlength={24}
							placeholder="Name it"
							aria-label="Name of your layout"
							class="h-7 w-36 text-xs"
							autofocus
							aria-invalid={refused !== null}
							title={refused ?? undefined}
						/>
						<Button type="submit" size="xs">Save</Button>
					</form>
				{:else if !layout.preset}
					<Button variant="outline" size="xs" onclick={() => (naming = true)}>Save my mix…</Button>
				{/if}
				<Button
					variant="ghost"
					size="icon-xs"
					aria-label="Close"
					onclick={() => (layout.open = false)}><XIcon /></Button
				>
			</span>
		</header>
		{#if refused && naming}<p class="border-b px-4 py-1.5 text-xs text-critical" role="alert">
				{refused}.
			</p>{/if}
		<div class="min-h-0 overflow-y-auto px-4 py-3">
			<div class="mb-3 grid grid-cols-3 gap-2 sm:grid-cols-4">
				{#each presets as p (p.name)}{@render card(p)}{/each}
			</div>
			{#if !shell.phone}
				<h3 class="mt-3 mb-1 flex items-baseline gap-2 border-t pt-3 text-xs font-semibold">
					This window
					<span class="font-normal text-muted-foreground"
						>{SHAPES[shell.shape]}; windows of another shape keep their own</span
					>
					{#if !shell.usual}<button
							type="button"
							class="ml-auto font-normal text-muted-foreground underline underline-offset-2 hover:text-foreground"
							onclick={() => shell.reset()}>As usual</button
						>{/if}
				</h3>
				{@render row('Sessions', PANES, shell.places.pane, (id) => shell.pinPane(id === 'stays'))}
				{@render row('Dock', DOCK, shell.dock, (id) =>
					layout.now.dock === 'classic'
						? shell.place({ dock: id as DockPlace })
						: putDock(id as DockPlace)
				)}
			{/if}
			{#each GROUPS as g (g.name)}
				<h3 class="mt-3 mb-1 border-t pt-3 text-xs font-semibold">{g.name}</h3>
				{#each g.parts as d (d.key)}
					{@const idle = d.idle?.(layout.now)}
					<div class="flex items-start gap-2 py-1 {idle ? 'opacity-40' : ''}">
						<span class="w-32 shrink-0 pt-0.5 text-xs text-muted-foreground" title={d.help}
							>{d.name}</span
						>
						<div class="flex min-w-0 flex-wrap gap-1">
							{#each Object.entries(d.options) as [id, says] (id)}
								{@const on = d.many
									? !(layout.now[d.key] as string[]).includes(id)
									: layout.now[d.key] === id}
								<button
									type="button"
									class="rounded-md border px-2 py-0.5 text-xs {on
										? 'border-foreground bg-foreground text-background'
										: 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'}"
									aria-pressed={on}
									disabled={idle}
									onclick={() => {
										if (!d.many) return layout.set({ [d.key]: id } as Partial<Choices>);
										layout.flip(d.key as 'bare' | 'off', id);
										if (d.key === 'off' && dock.pinned === id) dock.pinned = null;
									}}>{says}</button
								>
							{/each}
						</div>
					</div>
				{/each}
			{/each}
		</div>
	</section>
{/if}
