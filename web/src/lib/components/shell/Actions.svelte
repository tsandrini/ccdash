<script lang="ts">
	// "Actions", in the same place on every page: what can be done with what
	// the page shows. The list is the one a right click on the thing opens
	// elsewhere, and the "…" on its row.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import { Button } from '#lib/components/ui/button/index.js';
	import { menus } from '#lib/context-menu.svelte.js';
	import type { Menu } from '#lib/menu.js';
	import { shell } from '#lib/shell.svelte.js';

	let { menu }: { menu: () => Menu | null } = $props();
	let button = $state<HTMLElement | null>(null);
	const open = () => button && menus.under(button, menu());

	/** `a` outside a field. */
	function onkey(e: KeyboardEvent) {
		if (e.key !== 'a' || e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented) return;
		const field = 'input, textarea, select, [contenteditable], [role=dialog], [role=menu], .xterm';
		if ((e.target as HTMLElement).closest(field)) return;
		e.preventDefault();
		open();
	}
</script>

<svelte:window onkeydown={onkey} />
<Button
	bind:ref={button}
	variant={shell.phone ? 'ghost' : 'outline'}
	size={shell.phone ? 'icon' : 'sm'}
	class={shell.phone ? 'shrink-0' : 'h-8 shrink-0 gap-1'}
	aria-label="Actions"
	title={shell.phone ? undefined : 'What can be done here (a)'}
	aria-haspopup="menu"
	aria-expanded={menus.open && button !== null && menus.button === button}
	data-testid="actions"
	onclick={open}
	onkeydown={(e: KeyboardEvent) => {
		if (e.key !== 'ArrowDown') return;
		e.preventDefault();
		open();
	}}
>
	{#if shell.phone}<EllipsisIcon />{:else}Actions <ChevronDownIcon class="opacity-60" />{/if}
</Button>
