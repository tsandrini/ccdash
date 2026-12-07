<script lang="ts">
	// A setting of this device as a row: its words come from where the
	// device's settings are defined (`lib/settings.ts`), its control from
	// the page.
	import type { Snippet } from 'svelte';
	import { deviceSetting } from '#lib/settings.js';
	import SettingRow from './SettingRow.svelte';

	let {
		key,
		wide = false,
		small = false,
		changed = false,
		onreset,
		note,
		children
	}: {
		/** The setting's key (`device.theme`). */
		key: string;
		wide?: boolean;
		small?: boolean;
		changed?: boolean;
		onreset?: () => void;
		note?: Snippet;
		children: Snippet;
	} = $props();

	const setting = $derived(deviceSetting(key));
</script>

<SettingRow
	id={key}
	name={key}
	label={setting.label}
	help={setting.help}
	{wide}
	{small}
	{changed}
	{onreset}
	{note}
>
	{@render children()}
</SettingRow>
