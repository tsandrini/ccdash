<script lang="ts">
	// The top bar's theme menu.
	import MonitorIcon from '@lucide/svelte/icons/monitor';
	import MoonIcon from '@lucide/svelte/icons/moon';
	import PaletteIcon from '@lucide/svelte/icons/palette';
	import SunIcon from '@lucide/svelte/icons/sun';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import ThemeItems from './ThemeItems.svelte';

	let { size = 'icon' }: { size?: 'icon' | 'icon-sm' } = $props();
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger>
		{#snippet child({ props })}
			<Button variant="ghost" {size} aria-label="Theme" title="Theme" {...props}>
				{#if prefs.scheme !== 'neutral'}
					<PaletteIcon />
				{:else if prefs.theme === 'light'}
					<SunIcon />
				{:else if prefs.theme === 'dark'}
					<MoonIcon />
				{:else}
					<MonitorIcon />
				{/if}
			</Button>
		{/snippet}
	</DropdownMenu.Trigger>
	<DropdownMenu.Content align="end" class="max-h-[80vh] w-48 overflow-y-auto">
		<ThemeItems part="mode" />
		<DropdownMenu.Separator />
		<ThemeItems part="colours" />
	</DropdownMenu.Content>
</DropdownMenu.Root>
