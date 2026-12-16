<script lang="ts">
	// A dialog with more in it than fits a small box: a form, a list.
	// Centred on a wide screen and as tall as what it holds, up to the
	// window; on a phone the whole screen. Its heading and its buttons
	// stay in place, and what is between them scrolls inside.
	//
	// A form in it has its submit button in the footer: give the form an
	// id and the button `form={id}`.
	import type { Snippet } from 'svelte';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { cn } from '#lib/utils.js';

	let {
		open = $bindable(false),
		title,
		description,
		children,
		notice,
		footer,
		tall = false,
		stays = false,
		onclosed,
		class: className,
		'data-testid': testid
	}: {
		/** Whether it is shown. */
		open?: boolean;
		/** Its heading. */
		title: string;
		/** A line or two under the heading. */
		description?: Snippet;
		/** What scrolls. */
		children: Snippet;
		/** What has to be read before the buttons are used (a warning, an
		 * error): kept above them, out of what scrolls. */
		notice?: Snippet;
		/** The buttons, kept at the foot. */
		footer?: Snippet;
		/** As tall as the window lets it be, whatever it holds: for what
		 * grows and shrinks while it is used (a search narrows a list), so
		 * that the box does not jump. */
		tall?: boolean;
		/** Closed by its own buttons alone: no cross, and neither Escape nor
		 * a click beside it closes it. For what is shown once. */
		stays?: boolean;
		/** Called once it is closed and gone from the screen. */
		onclosed?: () => void;
		/** Classes for the box, its width for one. */
		class?: string;
		'data-testid'?: string;
	} = $props();
</script>

<Dialog.Root
	bind:open
	onOpenChangeComplete={(shown) => {
		if (!shown) onclosed?.();
	}}
>
	<Dialog.Content
		class={cn(
			'flex w-[min(96vw,44rem)] max-w-none flex-col gap-0 overflow-hidden p-0 max-sm:h-dvh max-sm:max-h-none max-sm:w-screen max-sm:max-w-none max-sm:rounded-none sm:max-w-none',
			tall ? 'h-[min(92dvh,56rem)]' : 'max-h-[min(92dvh,56rem)]',
			className
		)}
		showCloseButton={!stays}
		interactOutsideBehavior={stays ? 'ignore' : 'close'}
		escapeKeydownBehavior={stays ? 'ignore' : 'close'}
		data-testid={testid}
	>
		<Dialog.Header class="gap-1 border-b px-4 pt-3 pr-10 pb-2.5">
			<Dialog.Title>{title}</Dialog.Title>
			{#if description}
				<Dialog.Description class="text-xs">{@render description()}</Dialog.Description>
			{/if}
		</Dialog.Header>
		<div class="min-h-0 flex-1 overflow-x-hidden overflow-y-auto overscroll-contain px-4 py-3">
			{@render children()}
		</div>
		{#if notice}
			<!-- NOTE: no padding of its own, so that with nothing to say it takes no room -->
			<div class="flex shrink-0 flex-col px-4">{@render notice()}</div>
		{/if}
		{#if footer}
			<Dialog.Footer class="mx-0 mb-0 max-sm:rounded-none">
				{@render footer()}
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
