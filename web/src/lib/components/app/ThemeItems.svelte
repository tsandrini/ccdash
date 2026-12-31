<script lang="ts">
	// The theme's choices inside a menu: light, dark or the system's, or the
	// colour scheme. A scheme with one mode wears it whatever is picked.
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { prefs, type Theme } from '#lib/prefs.svelte.js';
	import { SCHEMES, WALLPAPER } from '#lib/theme.js';

	let { part }: { part: 'mode' | 'colours' } = $props();

	const MODES: [Theme, string][] = [
		['auto', 'System'],
		['light', 'Light'],
		['dark', 'Dark']
	];
</script>

{#if part === 'mode'}
	<DropdownMenu.RadioGroup value={prefs.theme} onValueChange={(v) => prefs.setTheme(v as Theme)}>
		<DropdownMenu.GroupHeading>Mode</DropdownMenu.GroupHeading>
		{#each MODES as [id, label] (id)}
			<DropdownMenu.RadioItem value={id} closeOnSelect={false}>{label}</DropdownMenu.RadioItem>
		{/each}
	</DropdownMenu.RadioGroup>
{:else}
	<DropdownMenu.RadioGroup value={prefs.scheme} onValueChange={(v) => prefs.setScheme(v)}>
		<DropdownMenu.GroupHeading>Colours</DropdownMenu.GroupHeading>
		<DropdownMenu.RadioItem value={WALLPAPER} closeOnSelect={false}
			>Wallpaper</DropdownMenu.RadioItem
		>
		{#each SCHEMES as s (s.id)}
			<DropdownMenu.RadioItem value={s.id} closeOnSelect={false}>{s.label}</DropdownMenu.RadioItem>
		{/each}
	</DropdownMenu.RadioGroup>
{/if}
