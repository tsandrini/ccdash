<script lang="ts">
	// The theme's menu, as a phone has it.
	import MonitorIcon from '@lucide/svelte/icons/monitor';
	import MoonIcon from '@lucide/svelte/icons/moon';
	import PaletteIcon from '@lucide/svelte/icons/palette';
	import SunIcon from '@lucide/svelte/icons/sun';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { prefs, type Theme } from '#lib/prefs.svelte.js';
	import { SCHEMES, WALLPAPER } from '#lib/theme.js';

	const MODES: [Theme, string][] = [
		['auto', 'System'],
		['light', 'Light'],
		['dark', 'Dark']
	];
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger>
		{#snippet child({ props })}
			<Button variant="ghost" size="icon" aria-label="Theme" title="Theme" {...props}>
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
		<DropdownMenu.RadioGroup value={prefs.theme} onValueChange={(v) => prefs.setTheme(v as Theme)}>
			<DropdownMenu.GroupHeading>Mode</DropdownMenu.GroupHeading>
			{#each MODES as [id, label] (id)}
				<DropdownMenu.RadioItem value={id} closeOnSelect={false}>{label}</DropdownMenu.RadioItem>
			{/each}
		</DropdownMenu.RadioGroup>
		<DropdownMenu.Separator />
		<DropdownMenu.RadioGroup value={prefs.scheme} onValueChange={(v) => prefs.setScheme(v)}>
			<DropdownMenu.GroupHeading>Colours</DropdownMenu.GroupHeading>
			<DropdownMenu.RadioItem value={WALLPAPER} closeOnSelect={false}
				>Wallpaper</DropdownMenu.RadioItem
			>
			{#each SCHEMES as s (s.id)}
				<DropdownMenu.RadioItem value={s.id} closeOnSelect={false}>{s.label}</DropdownMenu.RadioItem
				>
			{/each}
		</DropdownMenu.RadioGroup>
	</DropdownMenu.Content>
</DropdownMenu.Root>
