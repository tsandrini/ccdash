<script lang="ts">
	// A picture or a video over the page, as large as fits the window and
	// never cropped: a picture never larger than it is, a video as large as
	// the window lets it be, playing, with the browser's own controls.
	// Previous and next go through `items` in their order and stop at the
	// ends (the buttons, Left and Right, a swipe); Escape, the cross and a
	// click beside the file close it.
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
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { fmtBytes, fmtDate } from '#lib/format.js';
	import { loaded, plainClick, step, swipe, type Media } from '#lib/lightbox.js';

	let {
		items,
		anchor
	}: {
		/** The pictures and videos to go through, in the page's order. */
		items: Media[];
		/** The element a file is opened from (its tile, its thumbnail): the
		 * focus goes back to the last shown file's when the lightbox closes. */
		anchor?: (id: string) => HTMLElement | null | undefined;
	} = $props();

	/** A video's own controls take a finger's moves in its lowest part (CSS pixels). */
	const CONTROLS_PX = 80;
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
	/** Whether the video has the focus from a click or a tap, not from Tab. */
	let pointed = false;

	// NOTE: by the open file's id alone: a list fetched anew has new links for
	// the same files, and a new link would start a playing video again
	$effect.pre(() => {
		const id = current?.id;
		untrack(() => {
			around = loaded(items, id);
			pointed = false;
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
		// NOTE: a video reached with Tab keeps the arrows for its own controls (they seek)
		if (event.target instanceof HTMLMediaElement && !pointed) return;
		// NOTE: with Alt they are the browser's Back and Forward
		if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
		if (event.key === 'ArrowLeft') move(-1);
		else if (event.key === 'ArrowRight') move(1);
		else return;
		event.preventDefault();
	}

	function ontouchstart(event: TouchEvent) {
		touch = null;
		if (event.touches.length !== 1) return;
		const { clientX: x, clientY: y } = event.touches[0];
		const on = event.target;
		if (on instanceof HTMLVideoElement && y > on.getBoundingClientRect().bottom - CONTROLS_PX)
			return;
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
		if (event.target === event.currentTarget) close();
	}

	/** Ends a video for good when it leaves the page: no sound from a file
	 * that is no longer shown, and no more of it fetched. */
	function ends(video: HTMLVideoElement) {
		return () => {
			video.pause();
			video.removeAttribute('src');
			video.load();
		};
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
						<img
							src={item.url}
							alt={shown ? item.name : ''}
							class="max-h-full max-w-full bg-white object-contain {shown ? '' : 'hidden'}"
							data-testid={shown ? 'lightbox-image' : undefined}
							onerror={() => broken.push(item.id)}
						/>
					{:else}
						<!-- svelte-ignore a11y_media_has_caption (a file as it was attached: there are no captions to give) -->
						<video
							src={item.url}
							controls
							autoplay
							playsinline
							aria-label={item.name}
							class="h-auto w-[min(100cqw,calc(100cqh*var(--ratio,1.778)))] bg-black"
							data-testid="lightbox-video"
							onloadedmetadata={({ currentTarget: video }) =>
								// NOTE: its box is the picture's own, so a click beside it closes and the controls sit on it
								video.style.setProperty('--ratio', `${video.videoWidth / video.videoHeight}`)}
							onpointerdown={() => (pointed = true)}
							onblur={() => (pointed = false)}
							onerror={() => broken.push(item.id)}
							{@attach ends}
						></video>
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
