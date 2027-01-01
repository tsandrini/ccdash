<script lang="ts">
	// Light, dark or the system's, as three icons in one row of a menu: the
	// arrow keys go through them, and the menu stays open.
	import MonitorIcon from '@lucide/svelte/icons/monitor';
	import MoonIcon from '@lucide/svelte/icons/moon';
	import SunIcon from '@lucide/svelte/icons/sun';
	import { DropdownMenu } from 'bits-ui';
	import { prefs, type Theme } from '#lib/prefs.svelte.js';
	import { cn } from '#lib/utils.js';
	import type { Component } from 'svelte';

	const MODES: [Theme, string, Component][] = [
		['light', 'Light', SunIcon],
		['dark', 'Dark', MoonIcon],
		['auto', "The system's", MonitorIcon]
	];
</script>

<DropdownMenu.RadioGroup
	value={prefs.theme}
	onValueChange={(v) => prefs.setTheme(v as Theme)}
	class="flex rounded-md bg-muted p-0.5"
	aria-label="Light or dark"
>
	{#each MODES as [id, label, Icon] (id)}
		<DropdownMenu.RadioItem
			value={id}
			closeOnSelect={false}
			aria-label={label}
			title={label}
			class={cn(
				'flex h-6 w-8 cursor-default items-center justify-center rounded text-muted-foreground outline-none data-highlighted:text-foreground data-highlighted:ring-2 data-highlighted:ring-ring/40',
				prefs.theme === id && 'bg-background text-foreground shadow-xs'
			)}><Icon class="size-3.5" /></DropdownMenu.RadioItem
		>
	{/each}
</DropdownMenu.RadioGroup>
