<script lang="ts">
	// How one entry stands on each machine that said so: a dot, the machine,
	// what lies there and, where it was held back, why and what to do. Those
	// that have the published version are one line together.
	import type { HarnessEntry, HarnessOn } from '#lib/api/types.js';
	import { fmtDuration, fmtStamp } from '#lib/format.js';
	import { ON_LABEL, isHeld, onKind, onText, type OnKind } from '#lib/harness-machines.js';
	import { live } from '#lib/live/store.svelte.js';
	import { cn } from '#lib/utils.js';

	let { entry, machines }: { entry: HarnessEntry; machines: HarnessOn[] } = $props();

	const DOT: Record<OnKind, string> = {
		current: 'bg-good',
		behind: 'bg-working',
		taken: 'bg-warning',
		changed: 'bg-warning',
		failed: 'bg-critical'
	};
	const current = $derived(machines.filter((on) => onKind(on, entry) === 'current'));
	const others = $derived(
		machines
			.filter((on) => onKind(on, entry) !== 'current')
			.sort((a, b) => Number(isHeld(onKind(b, entry))) - Number(isHeld(onKind(a, entry))))
	);
</script>

{#if entry.published && entry.removed_at === null}
	<ul class="flex flex-col gap-1 text-xs" aria-label="On the machines" data-testid="harness-on">
		{#each others as on (on.host)}
			{@const kind = onKind(on, entry)}
			<li
				class={cn(
					'flex items-baseline gap-2 rounded-md px-2 py-1',
					isHeld(kind) && 'border border-warning/60 bg-warning/5'
				)}
				data-on={kind}
			>
				<i class={cn('inline-block size-2 shrink-0 rounded-full', DOT[kind])} aria-hidden="true"
				></i>
				<span class="min-w-0 flex-1 break-words">
					<span class="font-medium">{on.host}</span>
					<span class="text-muted-foreground">· {ON_LABEL[kind]} ·</span>
					{onText(on, entry)}
				</span>
				<span class="whitespace-nowrap text-muted-foreground" title={fmtStamp(on.at)}
					>{fmtDuration(Math.max(0, live.now - on.at))}</span
				>
			</li>
		{/each}
		<li class="flex items-baseline gap-2 px-2 py-0.5 text-muted-foreground" data-on="current">
			<i
				class={cn(
					'inline-block size-2 shrink-0 rounded-full',
					current.length ? DOT.current : 'bg-idle'
				)}
				aria-hidden="true"
			></i>
			<span class="min-w-0 flex-1">
				{#if current.length}
					Written as published on {current.map((on) => on.host).join(', ')}
				{:else if others.length}
					No machine has the published version
				{:else}
					No machine said yet that it has it
				{/if}
			</span>
		</li>
	</ul>
{/if}
