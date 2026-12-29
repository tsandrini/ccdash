<script lang="ts">
	// The panel's one context menu (`lib/context-menu.svelte.ts`), mounted
	// once in the shell: beside the pointer or under its "…", on a phone a
	// sheet. What it is about is marked while it is open.
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { menus } from '#lib/context-menu.svelte.js';
	import { filled } from '#lib/menu.js';
	import { shell } from '#lib/shell.svelte.js';
	import MenuItems from './MenuItems.svelte';

	const menu = $derived(menus.menu);
	const groups = $derived(filled(menu?.groups ?? []));
	const anchor = $derived.by(() => {
		const { x, y, width, height } = menus.at;
		return { getBoundingClientRect: () => new DOMRect(x, y, width, height) };
	});

	$effect(() => {
		const of = menus.open ? menus.of : null;
		of?.setAttribute('data-menu-open', '');
		return () => of?.removeAttribute('data-menu-open');
	});

	let content = $state<HTMLElement | null>(null);
	const beside = (e: Event) => menus.open && !shell.phone && !content?.contains(e.target as Node);

	/** A press beside the menu only closes it, as with every other menu here. */
	function onpointerdowncapture(e: PointerEvent) {
		menus.begin();
		if (!beside(e) || e.button !== 0) return;
		menus.open = false;
		menus.spent = true;
	}
	/** What the press that closed a menu, or the finger that opened one, ends in. */
	function onclickcapture(e: MouseEvent) {
		if (!menus.spent) return;
		menus.spent = false;
		e.preventDefault();
		e.stopPropagation();
	}
	function oncontextmenucapture(e: MouseEvent) {
		if (menus.spent && menus.open) {
			// NOTE: the long press that opened it, told by the browser as well: Android, Windows
			e.preventDefault();
			e.stopPropagation();
		} else if (beside(e)) menus.open = false;
	}
	function onkeydowncapture(e: KeyboardEvent) {
		menus.begin();
		if (e.key !== 'Tab' || !menus.open || shell.phone) return;
		// NOTE: nothing holds the focus in this menu: Tab would leave it open behind
		e.preventDefault();
		e.stopPropagation();
		menus.open = false;
	}

	/** A dialog a row opened has the focus; else it goes back to where it was. */
	function onCloseAutoFocus(e: Event) {
		e.preventDefault();
		const at = document.activeElement;
		const lost = !at || at === document.body || at.closest('[data-testid^=context-]');
		if (lost && !menus.open) menus.from?.focus({ preventScroll: true });
	}
</script>

<!-- NOTE: capture: before the element under it opens the next one -->
<svelte:window
	{onpointerdowncapture}
	{onclickcapture}
	{oncontextmenucapture}
	{onkeydowncapture}
	onwheel={(e) => beside(e) && (menus.open = false)}
/>

{#if shell.phone}
	<Sheet.Root bind:open={menus.open}>
		<Sheet.Content
			side="bottom"
			class="max-h-[85dvh] gap-0 overflow-y-auto rounded-t-2xl p-0 pb-[max(0.75rem,env(safe-area-inset-bottom))]"
			showCloseButton={false}
			data-testid="context-sheet"
			{onCloseAutoFocus}
		>
			<i class="mx-auto mt-2 h-1 w-9 shrink-0 rounded-full bg-foreground/15" aria-hidden="true"></i>
			<Sheet.Header class="px-5 pt-3 pb-1">
				<Sheet.Title class="truncate">{menu?.label}</Sheet.Title>
				<Sheet.Description class="sr-only">What can be done with it</Sheet.Description>
			</Sheet.Header>
			{#each groups as group, i (group[0].id)}
				{#if i}<hr class="mx-5 my-1" />{/if}
				<div class="flex flex-col px-2">
					{#each group as item (item.id)}
						{@const look = `flex min-h-12 items-center gap-3.5 rounded-lg px-3 text-left active:bg-accent disabled:opacity-50 [&_svg]:size-5 ${item.destructive ? 'text-destructive' : ''}`}
						{#snippet inside()}
							<item.icon class="shrink-0 opacity-70" />
							<span class="flex min-w-0 flex-col">
								<span class="font-medium">{item.label}</span>
								{#if item.why || item.about}
									<span class="text-xs text-muted-foreground">{item.why || item.about}</span>
								{/if}
							</span>
						{/snippet}
						{#if item.href !== undefined}
							<a
								href={item.href}
								download={item.download}
								target={item.download === undefined ? '_blank' : undefined}
								rel="noopener"
								class={look}
								data-testid="menu-{item.id}"
								onclick={() => (menus.open = false)}>{@render inside()}</a
							>
						{:else}
							<button
								type="button"
								class={look}
								disabled={Boolean(item.why)}
								data-testid="menu-{item.id}"
								onclick={() => {
									menus.open = false;
									void item.run();
								}}>{@render inside()}</button
							>
						{/if}
					{/each}
				</div>
			{/each}
		</Sheet.Content>
	</Sheet.Root>
{:else}
	<DropdownMenu.Root bind:open={menus.open}>
		{#key menus.turn}
			<!-- NOTE: a gap of 2 px, else letting go of the right button picks the row under it -->
			<!-- NOTE: with the page frozen, a right click on the next row would reach nothing -->
			<DropdownMenu.Content
				bind:ref={content}
				preventScroll={false}
				customAnchor={anchor}
				side={menus.button ? 'bottom' : 'right'}
				align={menus.button ? 'end' : 'start'}
				sideOffset={2}
				class="w-auto max-w-72 min-w-48"
				aria-label={menu?.label}
				data-testid="context-menu"
				oncontextmenu={(e: MouseEvent) => e.preventDefault()}
				{onCloseAutoFocus}
			>
				<MenuItems {groups} />
			</DropdownMenu.Content>
		{/key}
	</DropdownMenu.Root>
{/if}
