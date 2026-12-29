<script lang="ts">
	// The rows of a menu (`lib/menu.ts`) inside a `DropdownMenu.Content`:
	// one that cannot be done stands there switched off, with why.
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { filled, type MenuItem } from '#lib/menu.js';

	let { groups }: { groups: MenuItem[][] } = $props();
</script>

{#snippet inside(item: MenuItem)}
	<item.icon class="opacity-70" />
	<span class="flex min-w-0 flex-col">
		<span>{item.label}</span>
		{#if item.why || item.about}
			<span class="text-xs text-muted-foreground">{item.why || item.about}</span>
		{/if}
	</span>
{/snippet}

{#each filled(groups) as group, i (group[0].id)}
	{#if i}<DropdownMenu.Separator />{/if}
	{#each group as item (item.id)}
		{#if item.href !== undefined}
			<DropdownMenu.Item data-testid="menu-{item.id}">
				{#snippet child({ props })}
					<a
						href={item.href}
						download={item.download}
						target={item.download === undefined ? '_blank' : undefined}
						rel="noopener"
						{...props}>{@render inside(item)}</a
					>
				{/snippet}
			</DropdownMenu.Item>
		{:else}
			<DropdownMenu.Item
				variant={item.destructive ? 'destructive' : 'default'}
				disabled={Boolean(item.why)}
				data-testid="menu-{item.id}"
				onSelect={() => void item.run()}
			>
				{@render inside(item)}
			</DropdownMenu.Item>
		{/if}
	{/each}
{/each}
