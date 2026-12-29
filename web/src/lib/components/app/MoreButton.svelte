<script lang="ts">
	// The "…" of a thing: under it the menu a right click on the thing
	// opens (`lib/context-menu.svelte.ts`), so that nobody has to know of
	// the right click.
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import { Button } from '#lib/components/ui/button/index.js';
	import { menus } from '#lib/context-menu.svelte.js';
	import type { Menu } from '#lib/menu.js';

	let {
		menu,
		label
	}: {
		/** What it offers, asked when it opens. */
		menu: () => Menu | null;
		/** What the button is called: "Actions for storefront". */
		label: string;
	} = $props();

	let button = $state<HTMLElement | null>(null);
	const open = () => button && menus.under(button, menu());
</script>

<Button
	bind:ref={button}
	variant="ghost"
	size="icon-xs"
	aria-label={label}
	aria-haspopup="menu"
	aria-expanded={menus.open && button !== null && menus.button === button}
	onclick={open}
	onkeydown={(e: KeyboardEvent) => {
		if (e.key !== 'ArrowDown') return;
		e.preventDefault();
		open();
	}}
>
	<EllipsisIcon />
</Button>
