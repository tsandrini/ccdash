<script lang="ts">
	// The templates: texts kept under a name, put into the composer from
	// its menu. Each is a card of a name and a text; given on Save. While
	// nothing is being changed the cards follow the setting.
	import { untrack } from 'svelte';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Textarea } from '#lib/components/ui/textarea/index.js';
	import type { Template } from '#lib/prefs.svelte.js';

	let {
		value,
		disabled = false,
		onchange
	}: {
		value: Template[];
		disabled?: boolean;
		onchange: (value: Template[]) => void;
	} = $props();

	const copy = (list: Template[]) => list.map((t) => ({ name: t.name, text: t.text }));
	/** What would be kept: the ones with a name and a text. */
	const tidy = (list: Template[]) =>
		list
			.filter((t) => t.name.trim() && t.text.trim())
			.map((t) => ({ name: t.name.trim(), text: t.text }));
	const same = (a: Template[], b: Template[]) => JSON.stringify(a) === JSON.stringify(b);

	let draft = $state(untrack(() => copy(value)));
	let from = $state.raw(untrack(() => copy(value)));
	const dirty = $derived(!same(tidy(draft), copy(value)));

	$effect(() => {
		const now = copy(value);
		untrack(() => {
			if (same(tidy(draft), from)) draft = copy(now);
			from = now;
		});
	});
</script>

<div class="flex flex-col gap-2" data-testid="templates">
	{#each draft as t, i (i)}
		<div class="flex flex-col gap-1.5 rounded-md border p-2">
			<div class="flex items-center gap-1.5">
				<Input
					bind:value={t.name}
					{disabled}
					placeholder="Name"
					aria-label="Name of template {i + 1}"
					class="h-8 min-w-0 flex-1"
				/>
				<Button variant="ghost" size="xs" {disabled} onclick={() => draft.splice(i, 1)}
					>Remove</Button
				>
			</div>
			<Textarea
				bind:value={t.text}
				{disabled}
				rows={3}
				placeholder="Text"
				aria-label="Text of template {i + 1}"
				class="text-xs"
			/>
		</div>
	{:else}
		<p class="text-sm text-muted-foreground">None yet.</p>
	{/each}
	<div class="flex flex-wrap items-center gap-2">
		<Button
			variant="outline"
			size="sm"
			{disabled}
			onclick={() => draft.push({ name: '', text: '' })}><PlusIcon /> Add a template</Button
		>
		<Button size="sm" disabled={disabled || !dirty} onclick={() => onchange(tidy(draft))}
			>Save</Button
		>
		{#if dirty}
			<Button variant="ghost" size="sm" onclick={() => (draft = copy(value))}>Discard</Button>
		{/if}
	</div>
</div>
