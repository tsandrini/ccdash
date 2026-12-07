<script lang="ts">
	// A shared setting as a row: its words and control come from its
	// definition, its value from the hub and goes back there. A setting
	// with an editor of its own gives it as the row's content.
	import type { Snippet } from 'svelte';
	import { definitionOf, shared } from '#lib/settings.svelte.js';
	import SettingControl from './SettingControl.svelte';
	import SettingRow from './SettingRow.svelte';

	let {
		key,
		disabled = false,
		wide,
		note,
		children
	}: {
		/** The setting's key, as the hub defines it (`composer.vim`). */
		key: string;
		disabled?: boolean;
		/** The control under the words; by default for a longer text and a list. */
		wide?: boolean;
		note?: Snippet;
		/** An editor of its own instead of the kind's control. */
		children?: Snippet;
	} = $props();

	const def = $derived(definitionOf(key));
	const kind = $derived(def.kind);
	const under = $derived(
		wide ??
			(kind.type === 'list' || kind.type === 'custom' || (kind.type === 'text' && kind.multiline))
	);
</script>

<SettingRow
	id={key}
	name={key}
	label={def.label}
	help={def.help}
	wide={under}
	small={kind.type === 'switch'}
	changed={shared.isSet(key)}
	onreset={() => shared.reset(key)}
	error={shared.errors[key] ?? ''}
	{note}
>
	{#if children}
		{@render children()}
	{:else}
		<SettingControl
			{kind}
			value={shared.get(key)}
			label={def.label}
			{disabled}
			onchange={(value) => shared.set(key, value)}
		/>
	{/if}
</SettingRow>
