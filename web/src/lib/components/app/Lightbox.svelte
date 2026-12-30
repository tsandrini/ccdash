<script lang="ts">
	// A picture or a video over the page, as large as fits the window and
	// never cropped: a picture never larger than it is until it is zoomed
	// into (`ZoomPicture`), a video as large as the window lets it be,
	// playing, with the panel's player.
	// Previous and next go through `items` in their order and stop at the
	// ends (the buttons, Left and Right, a swipe over a whole picture);
	// Escape, the cross and a click beside the file close it.
	//
	// The open file is a history entry of the page (`page.state.lightbox`,
	// shallow routing): Back closes it and stays on the page, and moving
	// from file to file replaces that entry. A page gives it the list, puts
	// `onclick={(e) => viewer?.open(id, e)}` on each file's link, and one
	// instance per page shows them.
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
	import ImageOffIcon from '@lucide/svelte/icons/image-off';
	import XIcon from '@lucide/svelte/icons/x';
	import ZoomInIcon from '@lucide/svelte/icons/zoom-in';
	import ZoomOutIcon from '@lucide/svelte/icons/zoom-out';
	import ZoomPicture from '#lib/components/app/ZoomPicture.svelte';
	import VideoPlayer from '#lib/components/player/VideoPlayer.svelte';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { fmtBytes, fmtDate } from '#lib/format.js';
	import { loaded, plainClick, step, swipe, type Media } from '#lib/lightbox.js';
	import type { TakeFile } from '#lib/prompt-files.svelte.js';

	let {
		items,
		anchor,
		onstill = null
	}: {
		/** The pictures and videos to go through, in the page's order. */
		items: Media[];
		/** The element a file is opened from (its tile, its thumbnail): the
		 * focus goes back to the last shown file's when the lightbox closes. */
		anchor?: (id: string) => HTMLElement | null | undefined;
		/** Takes a video's still into the message being written on the page. */
		onstill?: TakeFile | null;
	} = $props();

	const CONTROL =
		'inline-flex size-10 shrink-0 items-center justify-center rounded-full bg-white/10 text-white outline-none hover:bg-white/20 focus-visible:ring-3 focus-visible:ring-white/60 [&_svg]:size-5';
	// NOTE: never on the file: beside it on a wide window, beside its name on a narrow one
	const ARROW = `${CONTROL} absolute bottom-(--b) aria-disabled:opacity-30 aria-disabled:hover:bg-white/10 sm:top-1/2 sm:bottom-auto sm:-translate-y-1/2`;

	const at = $derived(items.findIndex((item) => item.id === page.state.lightbox));
	const current = $derived<Media | undefined>(items[at]);
	const before = $derived(step(items, current?.id, -1));
	const after = $derived(step(items, current?.id, 1));

	/** What is in the page now: the open file and the pictures beside it. */
	let around = $state.raw<Media[]>([]);
	/** The files that did not load. */
	let broken = $state<string[]>([]);
	let content = $state<HTMLElement | null>(null);
	/** The file shown last, for the focus to go back to. */
	let last = '';
	let leaving = false;
	let touch: { x: number; y: number } | null = null;
	/** The open video's, when it is one. */
	let player = $state<VideoPlayer>();
	/** Those of the pictures in the page, by file. */
	const pictures = $state<Record<string, ZoomPicture | null>>({});
	/** The open picture's, when it is one that loaded. */
	const picture = $derived(current && pictures[current.id]);
	const zoomed = $derived(picture?.zoomed() ?? false);

	// NOTE: by the open file's id alone: a list fetched anew has new links for
	// the same files, and a new link would load a picture again
	$effect.pre(() => {
		const id = current?.id;
		untrack(() => {
			around = loaded(items, id);
			if (id) last = id;
			else {
				broken = [];
				leaving = false;
			}
		});
	});

	/**
	 * Opens a file over the page.
	 *
	 * @param id - One of `items`; any other is left alone.
	 * @param click - The click on the file's own link, when that is what
	 *   opens it: a plain one is taken from the link; one with Ctrl, Cmd,
	 *   Shift or Alt held, or on a file the list does not have, stays the
	 *   browser's (a new tab, a download).
	 */
	export function open(id: string, click?: MouseEvent) {
		if (!items.some((item) => item.id === id) || (click && !plainClick(click))) return;
		click?.preventDefault();
		void show(id, false);
	}

	function show(id: string, replace: boolean) {
		// NOTE: a write that a newer one overtakes rejects ("navigation aborted")
		return goto(location.pathname + location.search + location.hash, {
			shallow: true,
			replace,
			state: { ...page.state, lightbox: id }
		}).catch(() => {});
	}

	function move(by: -1 | 1) {
		const id = by < 0 ? before : after;
		if (id) void show(id, true);
	}

	function close() {
		// NOTE: once: a second step back would leave the page
		if (!current || leaving) return;
		leaving = true;
		history.back();
	}

	function onkeydown(event: KeyboardEvent) {
		// NOTE: what the player's own controls take (its seek bar the arrows) is not a move
		if (event.defaultPrevented) return;
		picture?.key(event);
		if (event.defaultPrevented) return;
		// NOTE: with Alt they are the browser's Back and Forward
		if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
		if (event.key === 'ArrowLeft') move(-1);
		else if (event.key === 'ArrowRight') move(1);
		else return player?.key(event);
		event.preventDefault();
	}

	function ontouchstart(event: TouchEvent) {
		touch = null;
		// NOTE: over a picture zoomed into, a finger moves the picture
		if (event.touches.length !== 1 || zoomed) return;
		const { clientX: x, clientY: y } = event.touches[0];
		if (event.target instanceof Element && event.target.closest('[data-player-controls]')) return;
		touch = { x, y };
	}

	function ontouchend(event: TouchEvent) {
		const from = touch;
		touch = null;
		if (!from || event.touches.length) return;
		const { clientX: x, clientY: y } = event.changedTouches[0];
		const by = swipe(x - from.x, y - from.y);
		if (by) move(by);
	}

	/** A click beside the file and its controls closes. */
	function beside(event: MouseEvent) {
		// NOTE: the second of a double click that opened it is none of its own
		if (event.target === event.currentTarget && event.detail < 2) close();
	}
</script>

<Dialog.Root
	open={Boolean(current)}
	onOpenChange={(shown) => {
		if (!shown) close();
	}}
>
	<Dialog.Content
		bind:ref={content}
		class="flex h-dvh w-screen max-w-none flex-col gap-0 rounded-none bg-black/90 p-0 text-white ring-0 [--b:max(0.5rem,env(safe-area-inset-bottom))] [--l:max(0.5rem,env(safe-area-inset-left))] [--r:max(0.5rem,env(safe-area-inset-right))] sm:max-w-none"
		showCloseButton={false}
		data-testid="lightbox"
		{onkeydown}
		onOpenAutoFocus={(event) => {
			// NOTE: the box itself, so that Enter held a moment too long downloads nothing
			event.preventDefault();
			content?.focus();
		}}
		onCloseAutoFocus={(event) => {
			const back = anchor?.(last);
			if (!back) return;
			event.preventDefault();
			back.focus();
		}}
	>
		{#if current}
			<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions (Escape and the cross close it too) -->
			<div
				class="flex shrink-0 items-center gap-2 pt-[max(0.5rem,env(safe-area-inset-top))] pr-(--r) pb-2 pl-[calc(var(--l)+0.5rem)]"
				onclick={beside}
			>
				<span class="mr-auto text-sm text-white/80 tabular-nums" data-testid="lightbox-count">
					{at + 1} of {items.length}
				</span>
				{#if picture}
					<button
						type="button"
						class={CONTROL}
						aria-label="Zoom in"
						aria-pressed={zoomed}
						title={zoomed ? 'Whole picture (0)' : 'Zoom in (+)'}
						data-testid="lightbox-zoom"
						onclick={() => picture.toggle()}
					>
						{#if zoomed}<ZoomOutIcon />{:else}<ZoomInIcon />{/if}
					</button>
				{/if}
				<a
					class={CONTROL}
					href={current.url}
					download={current.name}
					aria-label="Download {current.name}"
					title="Download"
					data-testid="lightbox-download"
				>
					<DownloadIcon />
				</a>
				<a
					class={CONTROL}
					href={current.url}
					target="_blank"
					rel="noopener noreferrer"
					aria-label="Open {current.name} in a new tab"
					title="Open in a new tab"
					data-testid="lightbox-tab"
				>
					<ExternalLinkIcon />
				</a>
				<button
					type="button"
					class={CONTROL}
					aria-label="Close"
					title="Close"
					data-testid="lightbox-close"
					onclick={close}
				>
					<XIcon />
				</button>
			</div>
			<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions (Escape and the cross close it too) -->
			<div
				class="[container-type:size] flex min-h-0 flex-1 touch-pan-y items-center justify-center pr-[calc(var(--r)-0.25rem)] pl-[calc(var(--l)-0.25rem)] sm:pr-[calc(var(--r)+3rem)] sm:pl-[calc(var(--l)+3rem)]"
				data-testid="lightbox-stage"
				onclick={beside}
				{ontouchstart}
				{ontouchend}
			>
				{#each around as item (item.id)}
					{@const shown = item.id === current.id}
					{#if broken.includes(item.id)}
						{#if shown}
							<p
								class="flex max-w-sm flex-col items-center gap-2 px-4 text-center text-sm text-white/80"
								role="alert"
								data-testid="lightbox-broken"
							>
								<ImageOffIcon class="size-8" />
								{item.name} did not load. The hub may no longer keep it, or its link ran out: load the
								page again.
							</p>
						{/if}
					{:else if item.kind === 'image'}
						<ZoomPicture
							bind:this={pictures[item.id]}
							src={item.url}
							name={item.name}
							{shown}
							onbeside={close}
							onerror={() => broken.push(item.id)}
						/>
					{:else}
						<VideoPlayer
							bind:this={player}
							src={items.find((i) => i.id === item.id)?.url ?? item.url}
							name={item.name}
							id={item.id}
							autoplay
							arrows={false}
							{onstill}
							testid="lightbox-video"
							class="w-[min(100cqw,calc(100cqh*var(--ratio)))] rounded-none"
						/>
					{/if}
				{/each}
			</div>
			<button
				type="button"
				class="{ARROW} left-(--l)"
				aria-label="Previous file"
				aria-disabled={!before}
				title={before ? 'Previous (Left)' : 'This is the first one'}
				data-testid="lightbox-prev"
				onclick={() => move(-1)}
			>
				<ChevronLeftIcon />
			</button>
			<button
				type="button"
				class="{ARROW} right-(--r)"
				aria-label="Next file"
				aria-disabled={!after}
				title={after ? 'Next (Right)' : 'This is the last one'}
				data-testid="lightbox-next"
				onclick={() => move(1)}
			>
				<ChevronRightIcon />
			</button>
			<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions (Escape and the cross close it too) -->
			<div
				class="flex shrink-0 flex-col items-center gap-0.5 pt-2 pr-[calc(var(--r)+3rem)] pb-[calc(var(--b)+0.25rem)] pl-[calc(var(--l)+3rem)] text-center"
				aria-live="polite"
				onclick={beside}
			>
				<Dialog.Title
					class="max-w-full truncate text-sm leading-normal font-medium"
					data-testid="lightbox-name"
				>
					{current.name}
				</Dialog.Title>
				<Dialog.Description class="text-xs text-white/70" data-testid="lightbox-facts">
					{[
						current.bytes === undefined ? '' : fmtBytes(current.bytes),
						current.at === undefined ? '' : fmtDate(current.at)
					]
						.filter(Boolean)
						.join(' · ')}
					<span class="sr-only">, file {at + 1} of {items.length}</span>
				</Dialog.Description>
			</div>
		{/if}
	</Dialog.Content>
</Dialog.Root>
