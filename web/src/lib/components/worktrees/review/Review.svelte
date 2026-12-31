<script lang="ts">
	// A worktree's changes to go through like a pull request: every file with
	// a tick for "seen", which goes away when the file changes again and then
	// shows only what is new; remarks on lines, sent together as one message;
	// where there is room, the files beside their diffs.
	import type { Snippet } from 'svelte';
	import { onDestroy, tick, untrack } from 'svelte';
	import type { Attachment } from 'svelte/attachments';
	import CheckIcon from '@lucide/svelte/icons/check';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import SendIcon from '@lucide/svelte/icons/send';
	import FoldVerticalIcon from '@lucide/svelte/icons/fold-vertical';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square-plus';
	import UnfoldVerticalIcon from '@lucide/svelte/icons/unfold-vertical';
	import type { ChangedFile, Session } from '#lib/api/types.js';
	import CopyButton from '#lib/components/app/CopyButton.svelte';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { compose } from '#lib/find.svelte.js';
	import { fmtDuration, plural } from '#lib/format.js';
	import { layout } from '#lib/layout.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { copyPath } from '#lib/menu-links.js';
	import type { Menu } from '#lib/menu.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import { byPath, reviewOf, type Look } from '#lib/review.svelte.js';
	import { cn } from '#lib/utils.js';
	import { Reading } from '#lib/worktree-reading.svelte.js';
	import { provideRemarkField } from './field.js';
	import FileDiff from './FileDiff.svelte';

	let {
		host,
		path,
		name,
		stamp = '',
		watch = false,
		large = false,
		session = null,
		onwords,
		end
	}: {
		host: string;
		path: string;
		/** What the worktree is called, for the message. */
		name: string;
		/** Changes when the machine reports the worktree changed: read again. */
		stamp?: string;
		/** A session works in it now. */
		watch?: boolean;
		/** It has the page: the keys are its own. */
		large?: boolean;
		/** The session the remarks go to; without one they are only kept. */
		session?: Session | null;
		/** You want to write the message they go with. */
		onwords?: () => void;
		/** What is offered beside the remarks: landing it. */
		end?: Snippet<[{ seen: boolean }]>;
	} = $props();

	/** Files beside the diffs, and a diff in two columns, from these widths on. */
	const TREE_ROOM = 900;
	const SPLIT_ROOM = 840;
	const FRESH_MS = 60_000;
	/** Frames a file that was jumped to is held at the top. */
	const SETTLE = 20;
	/** A row narrower than this has no button for its menu. */
	const WIDE_ROW = 480;
	/** A file with more changed lines is opened by hand. */
	const LONG = 900;

	/** Files opened and folded by hand. */
	let opened = $state<Record<string, boolean>>({});
	/** Only what is new in a file, or all of it; the first until you ask. */
	let only = $state<Record<string, boolean>>({});
	/** Files that came near: a long review has thousands of lines. */
	let near = $state<Record<string, boolean>>({});
	/** When a file was seen to change, between two readings. */
	let touched = $state<Record<string, number>>({});

	const target = $derived(`${host}\n${path}`);
	let reading = $state.raw<Reading | null>(null);
	const review = $derived(reviewOf(host, path));
	$effect.pre(() => {
		void target;
		const next = untrack(() => new Reading(host, path));
		reading = next;
		opened = {};
		only = {};
		near = {};
		touched = {};
		return () => next.stop();
	});
	/** A change came while the page was hidden: read when it shows again. */
	let stale = false;
	const wanted = () => {
		if (document.hidden) stale = true;
		else void reading?.read();
	};
	const offline = $derived(!live.connected(host));
	$effect(() => {
		void stamp;
		void reading;
		if (live.ready && !offline) untrack(wanted);
	});

	const changes = $derived(reading?.changes ?? null);
	const diffs = $derived(byPath(changes?.diff ?? ''));
	type Entry = {
		f: ChangedFile;
		dir: string;
		base: string;
		diff: string;
		is: Look;
		lines: number;
		said: number;
	};
	const entries = $derived(
		(changes?.files ?? [])
			.map((f): Entry => {
				const cut = f.path.lastIndexOf('/') + 1;
				const diff = diffs[f.path] ?? '';
				return {
					f,
					dir: f.path.slice(0, cut),
					base: f.path.slice(cut),
					diff,
					// NOTE: one without text has nothing but its numbers to compare
					is: review.standing(f.path, diff || `${f.status} ${f.added} ${f.removed}`),
					lines: (f.added ?? 0) + (f.removed ?? 0),
					said: review.remarks.filter((r) => r.path === f.path).length
				};
			})
			.sort((a, b) => a.dir.localeCompare(b.dir) || a.base.localeCompare(b.base))
	);
	/** Remarks on files that are not in the changes any more. */
	const lost = $derived(
		changes ? review.remarks.filter((r) => !changes.files.some((f) => f.path === r.path)).length : 0
	);
	type Filter = 'all' | 'look' | 'changed' | 'said';
	let filter = $state<Filter>('all');
	const seen = $derived(entries.filter((e) => e.is === 'seen').length);
	const FILTERS: { id: Filter; name: string; has: (e: Entry) => boolean }[] = [
		{ id: 'all', name: 'All', has: () => true },
		{ id: 'look', name: 'To see', has: (e) => e.is !== 'seen' },
		{ id: 'changed', name: 'Changed since', has: (e) => e.is === 'changed' },
		{ id: 'said', name: 'Remarks', has: (e) => e.said > 0 }
	];
	const counts = $derived(
		Object.fromEntries(FILTERS.map((x) => [x.id, entries.filter(x.has).length]))
	);
	$effect(() => {
		// NOTE: the last one seen would leave an empty list behind
		if (filter !== 'all' && !counts[filter]) filter = 'all';
	});
	const listed = $derived(entries.filter(FILTERS.find((x) => x.id === filter)!.has));
	const total = $derived(
		entries.reduce((n, e) => [n[0] + (e.f.added ?? 0), n[1] + (e.f.removed ?? 0)], [0, 0])
	);

	let before: Record<string, string> | null = null;
	// A file that changed between two readings is marked for a while.
	$effect(() => {
		const now = diffs;
		if (!changes) return void (before = null);
		untrack(() => {
			if (before)
				for (const [file, text] of Object.entries(now))
					if (before[file] !== text) touched[file] = Date.now();
			before = now;
		});
	});
	const fresh = (file: string) => {
		const at = touched[file];
		return at && live.now - live.skew - at < FRESH_MS ? at : null;
	};

	let room = $state(0);
	let diffRoom = $state(0);
	const tree = $derived(room >= TREE_ROOM);
	const split = $derived(
		layout.now.diff === 'two' || (layout.now.diff === 'room' && diffRoom >= SPLIT_ROOM)
	);

	// What is open: with room every file that is not seen yet, else none.
	const canOpen = (e: Entry) => Boolean(e.diff);
	const isOpen = (e: Entry) =>
		canOpen(e) && (opened[e.f.path] ?? (tree && e.is !== 'seen' && e.lines <= LONG));
	const anyOpen = $derived(listed.some(isOpen));
	const setAll = (open: boolean) =>
		(opened = Object.fromEntries(listed.map((e) => [e.f.path, open])));

	const watchNear =
		(file: string): Attachment<HTMLElement> =>
		(node) => {
			const observer = new IntersectionObserver(
				([entry]) => {
					if (!entry.isIntersecting) return;
					near[file] = true;
					observer.disconnect();
				},
				{ root: scroller, rootMargin: '900px 0px' }
			);
			observer.observe(node);
			return () => observer.disconnect();
		};

	let scroller = $state<HTMLElement | null>(null);
	/** What the head of the columns covers of it. */
	let headRoom = $state(0);
	let current = $state<string | null>(null);
	const row = (file: string) =>
		scroller?.querySelector<HTMLElement>(`[data-file="${CSS.escape(file)}"]`);
	async function go(e: Entry | undefined, open = true) {
		if (!e) return;
		current = e.f.path;
		if (open && canOpen(e)) opened[e.f.path] = true;
		await tick();
		// NOTE: diffs above it are built as they come near, and push it away again
		for (let n = 0; n < SETTLE; n++) {
			const [el, box] = [row(e.f.path), scroller];
			if (!el || !box || current !== e.f.path) return;
			const off = el.getBoundingClientRect().top - box.getBoundingClientRect().top - headRoom;
			if (Math.abs(off) >= 1) box.scrollTop += off;
			else if (n > 2) return;
			await new Promise(requestAnimationFrame);
		}
	}
	const step = (by: 1 | -1) => {
		const i = listed.findIndex((e) => e.f.path === current);
		void go(listed[i < 0 ? 0 : Math.min(listed.length - 1, Math.max(0, i + by))]);
	};
	const sees = (e: Entry) => e.diff || `${e.f.status} ${e.f.added} ${e.f.removed}`;
	/** Ticks a file; the next one to see takes its place. */
	function tickOff(e: Entry, on = e.is !== 'seen', move = false) {
		const i = listed.indexOf(e);
		const next = [...listed.slice(i + 1), ...listed.slice(0, i)].find((x) => x.is !== 'seen');
		review.look(e.f.path, sees(e), on);
		opened[e.f.path] = !on;
		delete only[e.f.path];
		if (on && move && next) void go(next);
	}

	let root = $state<HTMLElement | null>(null);
	let over = false;
	function onkeydown(e: KeyboardEvent) {
		if (e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented) return;
		const el = e.target as HTMLElement | null;
		if (el?.closest?.('input, textarea, select, [contenteditable], .xterm, [role=dialog]')) return;
		if (!large && !over && !root?.contains(el)) return;
		const at = listed.find((x) => x.f.path === current);
		const keys: Record<string, () => void> = {
			j: () => step(1),
			k: () => step(-1),
			v: () => at && tickOff(at, undefined, true),
			o: () => at && (opened[at.f.path] = !isOpen(at)),
			r: () => {
				if (!at) return;
				opened[at.f.path] = true;
				aboutFile(at.f.path);
			}
		};
		if (!keys[e.key]) return;
		e.preventDefault();
		keys[e.key]();
	}

	const aboutFile = (file: string) =>
		review.write({ path: file, line: null, side: 'now', code: '' });
	const waiting = $derived(review.open.length);
	const goesHere = $derived(session !== null && review.session === session.id);
	// NOTE: remarks from before a review knew its session
	$effect(() => {
		if (session && review.ready && review.session === null && waiting) review.session = session.id;
	});
	provideRemarkField(() => ({ host, session }));
	// What the remarks are measured against is what is shown.
	$effect(() => {
		const read = changes;
		if (read) untrack(() => review.take(read));
	});
	// The chat asks for a place in it.
	$effect(() => {
		const to = review.jump;
		if (!to || !changes || !scroller) return;
		untrack(() => {
			review.jump = null;
			filter = 'all';
			const e = entries.find((x) => x.f.path === to.path);
			if (e) void tick().then(() => go(e));
		});
	});

	const menuOf = (e: Entry) => (): Menu => ({
		label: e.f.path,
		groups: [
			[
				{
					id: 'seen',
					label: e.is === 'seen' ? 'Not seen' : 'Seen',
					icon: CheckIcon,
					run: () => tickOff(e)
				},
				{
					id: 'about',
					label: 'Say something about this file',
					icon: MessageSquareIcon,
					run: () => {
						opened[e.f.path] = true;
						aboutFile(e.f.path);
					}
				}
			],
			[{ ...copyPath(e.f.path), icon: CopyIcon }]
		]
	});
	onDestroy(() => reading?.stop());
	const LETTER: Record<string, string> = { new: 'new', added: 'new', deleted: 'deleted' };
</script>

<svelte:window {onkeydown} />
<svelte:document
	onvisibilitychange={() => {
		if (!stale || document.hidden) return;
		stale = false;
		void reading?.read();
	}}
/>

{#snippet numbers(e: Entry)}
	{#if e.f.added === null}<span class="text-muted-foreground">no text</span>
	{:else}
		{#if e.f.added || !e.f.removed}<span class="text-your-turn">+{e.f.added}</span>{/if}
		{#if e.f.removed}<span class="text-critical">−{e.f.removed}</span>{/if}
	{/if}
{/snippet}

{#snippet dot(e: Entry)}
	<span
		class={cn(
			'inline-flex size-3.5 shrink-0 items-center justify-center rounded-full',
			e.is === 'seen'
				? 'text-your-turn'
				: e.is === 'changed'
					? 'bg-working/20'
					: 'border border-foreground/25'
		)}
		title={{ seen: 'Seen', changed: 'Changed since you saw it', new: 'Not seen yet' }[e.is]}
	>
		{#if e.is === 'seen'}<CheckIcon class="size-3" />
		{:else if e.is === 'changed'}<i class="size-1.5 rounded-full bg-working"></i>{/if}
	</span>
{/snippet}

<section
	bind:this={root}
	bind:clientWidth={room}
	class="flex min-h-0 min-w-0 flex-1 flex-col"
	data-testid="review"
	aria-label="Review of {name}"
	onpointerenter={() => (over = true)}
	onpointerleave={() => (over = false)}
>
	{#if !changes || !review.ready}
		<p class="p-3 text-sm text-muted-foreground" role="status">
			{reading?.error ||
				(offline ? `${host} is offline: its files cannot be read now.` : `Reading it on ${host}…`)}
		</p>
	{:else if !entries.length}
		<p class="p-3 text-sm text-muted-foreground">Nothing here that its base checkout lacks.</p>
	{:else}
		<div class="flex flex-wrap items-center gap-x-1 gap-y-1 border-b px-3 py-1.5 text-xs">
			<div class="flex flex-wrap items-center gap-0.5" role="group" aria-label="Which files">
				{#each FILTERS as x (x.id)}
					{#if x.id === 'all' || counts[x.id]}
						<button
							type="button"
							class="rounded-md px-2 py-1 tabular-nums {filter === x.id
								? 'bg-foreground/[0.09] font-medium'
								: 'text-muted-foreground hover:text-foreground'}"
							aria-pressed={filter === x.id}
							onclick={() => (filter = x.id)}>{x.name} {counts[x.id]}</button
						>
					{/if}
				{/each}
			</div>
		</div>
		{#if reading?.error}<p class="border-b px-3 py-1.5 text-xs text-critical" role="alert">
				{reading.error}
			</p>{/if}
		{#if changes.truncated}<p class="border-b bg-warning/10 px-3 py-1.5 text-xs">
				There is more than is shown: the diff is cut at 512 kB, and large new files are listed
				without their content.
			</p>{/if}
		<div class="flex min-h-0 flex-1">
			{#if tree}
				<nav
					class="w-64 shrink-0 overflow-y-auto border-r py-1.5 text-[0.8125rem]"
					aria-label="Files"
					data-testid="review-files"
				>
					{#each listed as e, i (e.f.path)}
						{#if e.dir !== listed[i - 1]?.dir}
							<p
								class="mt-1.5 truncate px-3 py-0.5 text-left text-xs text-muted-foreground [direction:rtl] first:mt-0"
								title={e.dir}
							>
								<bdi>{e.dir || './'}</bdi>
							</p>
						{/if}
						<button
							type="button"
							class={cn(
								'flex w-full min-w-0 items-center gap-2 px-3 py-[3px] text-left hover:bg-foreground/[0.05]',
								current === e.f.path && 'bg-foreground/[0.08]',
								e.is === 'seen' && 'text-muted-foreground'
							)}
							{@attach contextMenu(menuOf(e))}
							onclick={() => go(e, e.is !== 'seen')}
						>
							{@render dot(e)}
							<span class="min-w-0 flex-1 truncate {e.f.status === 'deleted' ? 'line-through' : ''}"
								>{e.base}</span
							>
							{#if e.said}<span class="flex items-center gap-0.5 text-xs text-muted-foreground"
									><MessageSquareIcon class="size-3" />{e.said}</span
								>{/if}
							<span class="shrink-0 font-mono text-[0.68rem] tabular-nums"
								>{@render numbers(e)}</span
							>
						</button>
					{/each}
				</nav>
			{/if}
			<div
				bind:this={scroller}
				bind:clientWidth={diffRoom}
				class="min-w-0 flex-1 overflow-y-auto"
				data-testid="review-diffs"
			>
				<!-- The head of the columns below: the file, its lines, seen or not. -->
				<div
					bind:clientHeight={headRoom}
					class="sticky top-0 z-[6] flex h-7 items-center gap-2 bg-background pl-1 text-xs text-muted-foreground shadow-[inset_0_-1px_0_var(--border)]"
					data-testid="review-columns"
				>
					<button
						type="button"
						class="flex min-w-0 items-center gap-1 rounded px-1 py-0.5 hover:text-foreground"
						title={anyOpen ? 'Fold every file' : 'Open every file'}
						data-testid="review-fold"
						onclick={() => setAll(!anyOpen)}
						>{#if anyOpen}<FoldVerticalIcon class="size-3.5 shrink-0" />{:else}<UnfoldVerticalIcon
								class="size-3.5 shrink-0"
							/>{/if}
						<span class="truncate">{anyOpen ? 'Fold all' : 'Open all'}</span></button
					>
					{#if watch && !offline}<span
							class="inline-flex items-center gap-1"
							title="A session works in it: read again a moment after each of its steps"
							><i class="size-1.5 animate-pulse rounded-full bg-working"></i> live</span
						>{/if}
					<span class="ml-auto shrink-0 font-mono tabular-nums" title="Since {changes.base}"
						><span class="text-your-turn">+{total[0]}</span>
						<span class="text-critical">−{total[1]}</span></span
					>
					<span class="w-9 shrink-0 text-center">Seen</span>
				</div>
				{#each listed as e (e.f.path)}
					{@const since = e.is === 'changed' ? review.since(e.f.path, e.diff) : null}
					{@const part = Boolean(since?.fresh.size) && (only[e.f.path] ?? true)}
					{@const at = fresh(e.f.path)}
					{@const on = isOpen(e)}
					<article class="border-b" data-file={e.f.path}>
						<header
							class={cn(
								'sticky top-7 z-[5] flex min-h-8 min-w-0 items-center gap-2 bg-background pl-2',
								on && 'border-b',
								current === e.f.path && 'shadow-[inset_2px_0_0_var(--foreground)]'
							)}
							{@attach contextMenu(menuOf(e))}
						>
							<button
								type="button"
								class="flex min-w-0 flex-1 items-center gap-1.5 text-left text-[0.8125rem]"
								aria-expanded={on}
								disabled={!canOpen(e)}
								title={canOpen(e) ? e.f.path : `${e.f.path}\nNo text to show for this file`}
								onclick={() => {
									current = e.f.path;
									opened[e.f.path] = !on;
								}}
							>
								<ChevronRightIcon
									class={cn(
										'size-3.5 shrink-0 text-muted-foreground transition-transform',
										on && 'rotate-90',
										!canOpen(e) && 'opacity-0'
									)}
								/>
								<span
									class={cn(
										'flex min-w-0 items-baseline',
										e.f.status === 'deleted' && 'line-through',
										e.is === 'seen' && 'text-muted-foreground'
									)}
								>
									<span
										class="min-w-0 shrink-[999] truncate text-xs text-muted-foreground [direction:rtl]"
										><bdi>{e.dir}</bdi></span
									><span class="min-w-0 truncate font-medium">{e.base}</span>
								</span>
								{#if LETTER[e.f.status]}<span
										class="shrink-0 rounded bg-foreground/[0.07] px-1 text-[0.65rem] text-muted-foreground"
										>{LETTER[e.f.status]}</span
									>{/if}
								{#if at}<span
										class="inline-flex shrink-0 items-center gap-1 text-xs text-working"
										data-testid="changed-now"
										><i class="size-1.5 rounded-full bg-working"></i>{fmtDuration(
											Math.max(0, live.now - live.skew - at)
										)}</span
									>{/if}
							</button>
							{#if e.said}<span class="flex items-center gap-0.5 text-xs text-muted-foreground"
									><MessageSquareIcon class="size-3" />{e.said}</span
								>{/if}
							<span class="shrink-0 font-mono text-xs tabular-nums">{@render numbers(e)}</span>
							<!-- NOTE: a narrow row leaves it to the right click; a finger has none -->
							<span class={room < WIDE_ROW ? 'hidden pointer-coarse:block' : ''}
								><MoreButton label="Actions for {e.base}" menu={menuOf(e)} /></span
							>
							<span
								class="flex w-9 shrink-0 items-center justify-center self-stretch"
								title={e.is === 'changed'
									? 'Changed since you saw it. Seen (v)'
									: 'Seen (v): it comes back when the file changes again'}
							>
								<Checkbox
									bind:checked={
										() => e.is === 'seen',
										() => {
											current = e.f.path;
											tickOff(e, undefined, tree);
										}
									}
									bind:indeterminate={() => e.is === 'changed', () => {}}
									class={cn(
										// NOTE: its own click area is wider than the column, and would scroll the list
										'after:-inset-x-2.5',
										e.is === 'changed' ? 'border-working text-working' : 'border-foreground/30'
									)}
									aria-label="{e.base}: seen"
									data-testid="review-seen"
									data-is={e.is}
								/>
							</span>
						</header>
						{#if on}
							{#if since}
								<p
									class="flex flex-wrap items-center gap-x-2 border-b bg-working/[0.07] px-3 py-1 text-xs"
									data-testid="review-since"
								>
									<span>
										{[
											since.fresh.size ? `${plural(since.fresh.size, 'line')} new` : 'Nothing new',
											since.gone ? `${since.gone} gone` : ''
										]
											.filter(Boolean)
											.join(', ')} since you saw it {fmtDuration(
											Math.max(0, live.now - live.skew - review.looked[e.f.path].at)
										)} ago
									</span>
									{#if since.fresh.size}<button
											type="button"
											class="text-muted-foreground underline underline-offset-2 hover:text-foreground"
											onclick={() => (only[e.f.path] = !part)}
											>{part ? 'Show the whole change' : 'Only what is new'}</button
										>{/if}
								</p>
							{/if}
							{#if near[e.f.path]}
								<FileDiff
									path={e.f.path}
									diff={e.diff}
									{review}
									{since}
									only={part}
									split={split && Boolean(e.f.removed) && Boolean(e.f.added)}
									wrap={prefs.codeWrap || layout.now.diffwrap === 'wrap'}
								/>
							{:else}
								<div
									style:height="{Math.min(60, e.lines + 6) * 1.125}rem"
									{@attach watchNear(e.f.path)}
								></div>
							{/if}
						{/if}
					</article>
				{/each}
				{#if large}<p class="px-3 py-3 text-xs text-muted-foreground">
						j k next and previous file · v seen · o open · r say something · esc back to the chat
					</p>{/if}
			</div>
		</div>
		<footer class="flex flex-wrap items-center gap-2 border-t bg-muted/30 px-3 py-1.5 text-xs">
			<span class="flex items-center gap-2 text-muted-foreground tabular-nums">
				<span class="h-1.5 w-16 overflow-hidden rounded-full bg-foreground/10"
					><i
						class="block h-full rounded-full bg-your-turn transition-[width] duration-300"
						style:width="{(100 * seen) / entries.length}%"
					></i></span
				>
				{seen} of {entries.length} seen
			</span>
			{#if lost}<span class="text-muted-foreground"
					>{plural(lost, 'remark')} on files that are not changed any more</span
				>{/if}
			<span class="ml-auto flex items-center gap-1.5">
				{#if waiting && session && !goesHere}
					<Button
						variant="outline"
						size="xs"
						title="They were made in another session"
						onclick={() => (review.session = session.id)}
						>Bring {plural(waiting, 'remark')} here</Button
					>
				{:else if waiting && session}
					{#if session.activity !== 'gone'}
						<button
							type="button"
							class="rounded px-1 py-0.5 text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
							title={review.goes
								? 'They show in the message field, and go with what you write there'
								: 'They wait here until you attach them'}
							data-testid="review-words"
							onclick={() => {
								if (review.goes) onwords?.();
								else review.goes = true;
							}}
							>{review.goes
								? `${plural(waiting, 'remark')} with your next message`
								: `Attach ${plural(waiting, 'remark')}`}</button
						>
						<Button
							size="xs"
							data-testid="review-send"
							needs="sessions:reply"
							disabled={Boolean(compose.why)}
							title={compose.why ?? 'They go to Claude at once, without waiting for your message'}
							onclick={() => compose.sendReview(review.name)}><SendIcon /> Send now</Button
						>
					{:else}
						<CopyButton
							label="Copy {plural(waiting, 'remark')}"
							text={() => review.message(name)}
							oncopied={() => review.sent(review.open.map((r) => r.id))}
						/>
					{/if}
				{/if}
				{@render end?.({ seen: seen === entries.length && !waiting })}
			</span>
		</footer>
	{/if}
</section>
