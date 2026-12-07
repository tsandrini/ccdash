<script lang="ts">
	// A longer text of a setting: written here, given on Save. While it
	// is not being changed it follows the setting (another device's
	// change shows).
	import type { Snippet } from 'svelte';
	import { untrack } from 'svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Textarea } from '#lib/components/ui/textarea/index.js';

	let {
		value,
		label,
		disabled = false,
		max,
		code = false,
		rows = 8,
		onchange,
		after
	}: {
		value: string;
		label: string;
		disabled?: boolean;
		max: number;
		code?: boolean;
		rows?: number;
		onchange: (value: string) => void;
		/** Beside the buttons: what a save found. */
		after?: Snippet;
	} = $props();

	let draft = $state(untrack(() => value));
	/** The setting's text the draft began from. */
	let from = $state(untrack(() => value));
	const dirty = $derived(draft !== value);

	$effect(() => {
		const now = value;
		untrack(() => {
			if (draft === from) draft = now;
			from = now;
		});
	});
</script>

<div class="flex flex-col gap-2">
	<Textarea
		bind:value={draft}
		{rows}
		{disabled}
		maxlength={max}
		spellcheck={false}
		aria-label={label}
		class="text-xs {code ? 'font-mono' : ''}"
	/>
	<div class="flex flex-wrap items-center gap-2">
		<Button size="sm" disabled={disabled || !dirty} onclick={() => onchange(draft)}>Save</Button>
		{#if dirty}
			<Button variant="ghost" size="sm" onclick={() => (draft = value)}>Discard</Button>
		{/if}
		{@render after?.()}
	</div>
</div>
