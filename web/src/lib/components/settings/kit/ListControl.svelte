<script lang="ts">
	// A list of short texts in an order: each on a line of its own with
	// its place, moved up and down, removed, added to. Given on Save;
	// while it is not being changed it follows the setting.
	import { untrack } from 'svelte';
	import ArrowDownIcon from '@lucide/svelte/icons/arrow-down';
	import ArrowUpIcon from '@lucide/svelte/icons/arrow-up';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import XIcon from '@lucide/svelte/icons/x';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';

	let {
		value,
		label,
		disabled = false,
		max,
		maxItems,
		onchange
	}: {
		value: string[];
		label: string;
		disabled?: boolean;
		/** The longest an entry may be. */
		max: number;
		maxItems: number;
		onchange: (value: string[]) => void;
	} = $props();

	const tidy = (list: string[]) => list.map((s) => s.trim()).filter(Boolean);
	const same = (a: string[], b: string[]) => a.length === b.length && a.every((s, i) => s === b[i]);

	let draft = $state(untrack(() => [...value]));
	let from = $state.raw(untrack(() => [...value]));
	const dirty = $derived(!same(tidy(draft), value));

	$effect(() => {
		const now = value;
		untrack(() => {
			if (same(tidy(draft), from)) draft = [...now];
			from = [...now];
		});
	});

	function move(i: number, by: number) {
		const j = i + by;
		if (j < 0 || j >= draft.length) return;
		[draft[i], draft[j]] = [draft[j], draft[i]];
	}
</script>

<div class="flex flex-col gap-1.5" role="group" aria-label={label}>
	{#each draft, i}
		<div class="flex items-center gap-1.5">
			<span class="w-5 shrink-0 text-right text-xs text-muted-foreground tabular-nums">{i + 1}</span
			>
			<Input
				bind:value={draft[i]}
				{disabled}
				maxlength={max}
				aria-label="{label} {i + 1}"
				class="h-8 min-w-0 flex-1"
			/>
			<Button
				variant="ghost"
				size="icon-xs"
				disabled={disabled || i === 0}
				aria-label="Move {i + 1} up"
				onclick={() => move(i, -1)}><ArrowUpIcon /></Button
			>
			<Button
				variant="ghost"
				size="icon-xs"
				disabled={disabled || i === draft.length - 1}
				aria-label="Move {i + 1} down"
				onclick={() => move(i, 1)}><ArrowDownIcon /></Button
			>
			<Button
				variant="ghost"
				size="icon-xs"
				{disabled}
				aria-label="Remove {i + 1}"
				onclick={() => draft.splice(i, 1)}><XIcon /></Button
			>
		</div>
	{/each}
	<div class="flex flex-wrap items-center gap-2 pl-6.5">
		<Button
			variant="outline"
			size="sm"
			disabled={disabled || draft.length >= maxItems}
			onclick={() => draft.push('')}><PlusIcon /> Add</Button
		>
		<Button size="sm" disabled={disabled || !dirty} onclick={() => onchange(tidy(draft))}
			>Save</Button
		>
		{#if dirty}
			<Button variant="ghost" size="sm" onclick={() => (draft = [...value])}>Discard</Button>
		{/if}
	</div>
</div>
