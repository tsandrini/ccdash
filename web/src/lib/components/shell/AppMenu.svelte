<script lang="ts">
	// ccdash's own corner, at the rail's foot: its logo and name, and behind
	// them everything about ccdash itself and not about a page: whether it is
	// connected, its settings, the keys.
	import CircleHelpIcon from '@lucide/svelte/icons/circle-help';
	import { page } from '$app/state';
	import ModeSwitch from '#lib/components/app/ModeSwitch.svelte';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { help } from '#lib/help.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { isOffered, viewOf, views } from '#lib/nav-views.js';
	import { cn } from '#lib/utils.js';
	import Brand from './Brand.svelte';

	const well = $derived(live.conn.kind === 'live');
	const settings = views.find((v) => v.id === 'settings')!;
	const here = $derived(viewOf(page.url.pathname)?.id === settings.id);
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger>
		{#snippet child({ props })}
			<button
				{...props}
				type="button"
				class={cn(
					'mt-1 flex w-full shrink-0 flex-col items-center gap-1 rounded-lg py-1.5 text-[11px] leading-none font-semibold tracking-tight text-sidebar-foreground outline-none hover:bg-sidebar-foreground/6 focus-visible:ring-2 focus-visible:ring-ring/50 data-[state=open]:bg-sidebar-foreground/8',
					here && 'bg-sidebar-foreground/10 hover:bg-sidebar-foreground/10'
				)}
				aria-current={here ? 'page' : undefined}
				title={well ? 'ccdash: settings, keys and help' : `ccdash: ${live.conn.text}`}
				aria-label="ccdash: settings, keys and help"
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
		{#each settings.groups as group, i (i)}
			<DropdownMenu.Group>
				<DropdownMenu.GroupHeading>{i ? group.label : 'Settings'}</DropdownMenu.GroupHeading>
				{#each group.items.filter(isOffered) as item (item.href)}
					{@const on = item.match(page.url.pathname)}
					<DropdownMenu.Item class={cn(on && 'bg-accent/60 font-medium')}>
						{#snippet child({ props })}
							<a {...props} href={item.href} aria-current={on ? 'page' : undefined}
								><item.icon /> {item.label}</a
							>
						{/snippet}
					</DropdownMenu.Item>
				{/each}
			</DropdownMenu.Group>
		{/each}
		<DropdownMenu.Separator />
		<div class="flex items-center justify-between py-0.5 pr-1 pl-2 text-sm">
			Light or dark <ModeSwitch />
		</div>
		<DropdownMenu.Item onSelect={() => help.show()} data-testid="app-help">
			<CircleHelpIcon /> Keys and help
			<DropdownMenu.Shortcut>?</DropdownMenu.Shortcut>
		</DropdownMenu.Item>
	</DropdownMenu.Content>
</DropdownMenu.Root>
