<script lang="ts">
	// ccdash's own corner, at the rail's foot: its logo and name, and behind
	// them what is about ccdash and not about a page: whether it is
	// connected, the keys, the theme.
	import CircleHelpIcon from '@lucide/svelte/icons/circle-help';
	import PaletteIcon from '@lucide/svelte/icons/palette';
	import SunMoonIcon from '@lucide/svelte/icons/sun-moon';
	import ThemeItems from '#lib/components/app/ThemeItems.svelte';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { help } from '#lib/help.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import Brand from './Brand.svelte';

	const well = $derived(live.conn.kind === 'live');
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger>
		{#snippet child({ props })}
			<button
				{...props}
				type="button"
				class="mt-1 flex w-full shrink-0 flex-col items-center gap-1 rounded-lg py-1.5 text-[11px] leading-none font-semibold tracking-tight text-sidebar-foreground outline-none hover:bg-sidebar-foreground/6 focus-visible:ring-2 focus-visible:ring-ring/50 data-[state=open]:bg-sidebar-foreground/8"
				title={well ? 'ccdash: keys and help, theme' : `ccdash: ${live.conn.text}`}
				aria-label="ccdash: keys and help, theme"
				data-testid="app-menu"
			>
				<span class="relative">
					<img src="/icon.svg" alt="" width="24" height="24" />
					{#if !well}<i
							class="absolute -top-1 -right-1 size-2.5 rounded-full bg-warning ring-2 ring-sidebar"
						></i>{/if}
				</span>
				ccdash
			</button>
		{/snippet}
	</DropdownMenu.Trigger>
	<DropdownMenu.Content side="right" align="end" class="w-60">
		<div class="px-2 pt-2 pb-2.5"><Brand /></div>
		<DropdownMenu.Separator />
		<DropdownMenu.Item onSelect={() => help.show()} data-testid="app-help">
			<CircleHelpIcon /> Keys and help
			<DropdownMenu.Shortcut>?</DropdownMenu.Shortcut>
		</DropdownMenu.Item>
		<DropdownMenu.Sub>
			<DropdownMenu.SubTrigger><SunMoonIcon /> Light or dark</DropdownMenu.SubTrigger>
			<DropdownMenu.SubContent class="w-40"><ThemeItems part="mode" /></DropdownMenu.SubContent>
		</DropdownMenu.Sub>
		<DropdownMenu.Sub>
			<DropdownMenu.SubTrigger><PaletteIcon /> Colours</DropdownMenu.SubTrigger>
			<DropdownMenu.SubContent class="max-h-[80vh] w-48 overflow-y-auto"
				><ThemeItems part="colours" /></DropdownMenu.SubContent
			>
		</DropdownMenu.Sub>
	</DropdownMenu.Content>
</DropdownMenu.Root>
