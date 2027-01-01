<script lang="ts">
	// Where the dock goes in windows of this shape. Dragging its head does
	// the same.
	import CheckIcon from '@lucide/svelte/icons/check';
	import PanelBottomIcon from '@lucide/svelte/icons/panel-bottom';
	import PanelRightIcon from '@lucide/svelte/icons/panel-right';
	import PanelRightOpenIcon from '@lucide/svelte/icons/panel-right-open';
	import FloatIcon from '@lucide/svelte/icons/picture-in-picture-2';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { PLACE_NAMES, putDock } from '#lib/dock-move.svelte.js';
	import { DOCKS } from '#lib/places.js';
	import { shell } from '#lib/shell.svelte.js';

	const ICONS = {
		right: PanelRightIcon,
		bottom: PanelBottomIcon,
		float: FloatIcon,
		over: PanelRightOpenIcon
	};
	const WINDOWS = { wide: 'wide', small: 'small', upright: 'upright' };
	const Now = $derived(ICONS[shell.dock]);
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger>
		{#snippet child({ props })}
			<Button
				{...props}
				variant="ghost"
				size="icon-xs"
				aria-label="Where the dock is"
				title="Where the dock is: {PLACE_NAMES[
					shell.dock
				].toLowerCase()}. You can also drag it by its head"
				data-testid="dock-place"><Now /></Button
			>
		{/snippet}
	</DropdownMenu.Trigger>
	<DropdownMenu.Content align="end" class="w-56">
		{#each DOCKS as place (place)}
			{@const Icon = ICONS[place]}
			{@const why = shell.notThere(place)}
			<DropdownMenu.Item
				disabled={Boolean(why)}
				onSelect={() => putDock(place)}
				data-testid="dock-place-{place}"
			>
				<Icon />
				<span class="min-w-0 flex-1"
					>{PLACE_NAMES[place]}{#if why}<span class="block text-xs">{why}</span>{/if}</span
				>
				{#if shell.dock === place}<CheckIcon class="ml-auto" />{/if}
			</DropdownMenu.Item>
		{/each}
		<DropdownMenu.Separator />
		<p class="px-2 py-1 text-xs text-muted-foreground">
			For {WINDOWS[shell.shape]} windows; others keep their own.
		</p>
	</DropdownMenu.Content>
</DropdownMenu.Root>
