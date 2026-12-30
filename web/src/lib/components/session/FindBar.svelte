<script lang="ts">
	// Find in this session: over the chat's top edge. Enter goes to the next
	// older place, Shift Enter back; Escape closes it.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import ChevronUpIcon from '@lucide/svelte/icons/chevron-up';
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import XIcon from '@lucide/svelte/icons/x';
	import { Button } from '#lib/components/ui/button/index.js';
	import { find, PLACES, type Where } from '#lib/find.svelte.js';
	import { fmtStamp } from '#lib/format.js';
	import { untrack } from 'svelte';
	import type { Convo } from './convo.svelte.js';

	let { convo }: { convo: Convo } = $props();
	const every = $derived(find.everywhere(convo));
	const hits = $derived(find.only ? every.filter((h) => h.where === find.only) : every);
	const at = $derived(hits[find.n]);
	let timer: ReturnType<typeof setTimeout> | undefined;

	function typed(text: string) {
		clearTimeout(timer);
		timer = setTimeout(() => {
			find.text = text;
			find.n = 0;
			void find.all(convo);
			if (text.trim().length > 1) void find.go(find.hits(convo)[0]);
			else find.mark();
		}, 180);
	}
	function only(w: Where) {
		find.only = find.only === w ? null : w;
		find.n = 0;
		void find.go(find.hits(convo)[0]);
	}
	function step(by: number) {
		if (!hits.length) return;
		find.n = (find.n + by + hits.length) % hits.length;
		void find.go(hits[find.n]);
	}
	$effect(() => {
		void convo.changed.n;
		untrack(() => setTimeout(() => find.open && find.mark(), 60));
	});
</script>

<div
	class="absolute top-2 right-3 z-20 flex w-[min(30rem,calc(100%-1.5rem))] flex-col gap-1 rounded-lg border bg-popover p-1.5 text-popover-foreground shadow-lg"
	role="search"
	data-testid="find"
>
	<div class="flex items-center gap-1">
		<input
			type="text"
			class="h-7 min-w-0 flex-1 bg-transparent px-2 text-sm outline-none placeholder:text-muted-foreground"
			placeholder="Find in this session"
			aria-label="Find in this session"
			value={find.text}
			oninput={(e) => typed(e.currentTarget.value)}
			onkeydown={(e) => {
				if (e.key === 'Enter') {
					e.preventDefault();
					step(e.shiftKey ? -1 : 1);
				} else if (e.key === 'Escape') {
					e.preventDefault();
					find.close();
				}
			}}
		/>
		<span class="shrink-0 text-xs text-muted-foreground tabular-nums">
			{#if find.text.trim().length > 1}{hits.length
					? `${find.n + 1} of ${hits.length}`
					: find.loading
						? ''
						: 'nothing'}{/if}
		</span>
		{#if find.loading}<LoaderCircleIcon
				class="size-3.5 shrink-0 animate-spin text-muted-foreground"
				aria-label="Reading earlier parts"
			/>{/if}
		<Button
			variant="ghost"
			size="icon-xs"
			aria-label="Older"
			title="Older (Enter)"
			onclick={() => step(1)}><ChevronUpIcon /></Button
		>
		<Button
			variant="ghost"
			size="icon-xs"
			aria-label="Newer"
			title="Newer (Shift Enter)"
			onclick={() => step(-1)}><ChevronDownIcon /></Button
		>
		<Button variant="ghost" size="icon-xs" aria-label="Close" onclick={() => find.close()}
			><XIcon /></Button
		>
	</div>
	{#if every.length || find.only}
		<div class="flex items-center gap-1 px-1 pb-0.5 text-xs text-muted-foreground">
			{#each PLACES as w (w)}
				{@const n = every.filter((h) => h.where === w).length}
				{#if n || find.only === w}<button
						type="button"
						class="rounded-full border px-2 py-0.5 tabular-nums {find.only === w
							? 'border-foreground bg-foreground text-background'
							: 'hover:bg-accent/50 hover:text-foreground'}"
						aria-pressed={find.only === w}
						onclick={() => only(w)}>{w} {n}</button
					>{/if}
			{/each}
			{#if at}<span class="ml-auto truncate pr-1">{fmtStamp(at.at)}</span>{/if}
		</div>
	{/if}
</div>
