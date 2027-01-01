<script lang="ts">
	// A worktree's changes, in two ways. Beside the chat they are to glance
	// at: each file, what became of it and how much, as it changes. Large they
	// are to review like a pull request: the files as a tree, a tick for
	// "seen" that goes away when the file changes again and then shows only
	// what is new, a word to find in all of it. Remarks on lines are made in
	// both, and sent together as one message.
	import type { Snippet } from 'svelte';
	import { onDestroy, tick, untrack } from 'svelte';
	import type { Attachment } from 'svelte/attachments';
	import ArrowDownIcon from '@lucide/svelte/icons/arrow-down';
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import ArrowUpIcon from '@lucide/svelte/icons/arrow-up';
	import CheckIcon from '@lucide/svelte/icons/check';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import ChevronUpIcon from '@lucide/svelte/icons/chevron-up';
	import ColumnsIcon from '@lucide/svelte/icons/columns-2';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
	import ListTreeIcon from '@lucide/svelte/icons/list-tree';
	import PanelLeftIcon from '@lucide/svelte/icons/panel-left';
	import PilcrowIcon from '@lucide/svelte/icons/pilcrow';
	import RowsIcon from '@lucide/svelte/icons/rows-2';
	import SearchIcon from '@lucide/svelte/icons/search';
	import SendIcon from '@lucide/svelte/icons/send';
	import WrapTextIcon from '@lucide/svelte/icons/wrap-text';
	import XIcon from '@lucide/svelte/icons/x';
	import FoldVerticalIcon from '@lucide/svelte/icons/fold-vertical';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square-plus';
	import UnfoldVerticalIcon from '@lucide/svelte/icons/unfold-vertical';
	import type { ChangedFile, Session } from '#lib/api/types.js';
	import CopyButton from '#lib/components/app/CopyButton.svelte';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import { contextMenu, menus } from '#lib/context-menu.svelte.js';
	import { compose } from '#lib/find.svelte.js';
	import { fmtDuration, plural } from '#lib/format.js';
	import { layout } from '#lib/layout.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { copyPath } from '#lib/menu-links.js';
	import type { Menu } from '#lib/menu.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import { rangesIn } from '#lib/ranges.js';
	import { foundIn, withoutBlanks, type Found } from '#lib/review.js';
	import { ALL } from '#lib/review-around.js';
	import { reviewTools } from '#lib/review-tools.svelte.js';
	import { inTreeOrder, isGenerated, kindOf, pathHas, type FileKind } from '#lib/review-tree.js';
	import { byPath, reviewOf, type ReviewView } from '#lib/review.svelte.js';
	import { cn } from '#lib/utils.js';
	import { Reading } from '#lib/worktree-reading.svelte.js';
	import { provideRemarkField } from './field.js';
	import FileDiff from './FileDiff.svelte';
	import FileMark from './FileMark.svelte';
	import ReviewTree from './ReviewTree.svelte';
	import type { TreeFile } from './tree-file.js';

	let {
		host,
		path,
		name,
		stamp = '',
		watch = false,
		large = false,
		session = null,
		sheet = false,
		reveal,
		onlarge,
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
		/** It is the review, with the page to itself: the keys are its own. */
		large?: boolean;
		/** The session the remarks go to; without one they are only kept. */
		session?: Session | null;
		/** It is in a sheet over the page: nothing else leads back from the review. */
		sheet?: boolean;
		/** Shows a file of it in a file manager: where, and why it cannot. */
		reveal?: { about: string; why?: string; run: (file: string) => void };
		/** You want the review, or back from it. */
		onlarge: () => void;
		/** You want to write the message they go with. */
		onwords?: () => void;
		/** What is offered beside the remarks: landing it. */
		end?: Snippet<[{ seen: boolean }]>;
	} = $props();

	/** Files beside the diffs, and a diff in two columns, from these widths on. */
	const TREE_ROOM = 720;
	const SPLIT_ROOM = 840;
	/** Under this two columns are none, also when they are picked. */
	const SPLIT_LEAST = 480;
	const FRESH_MS = 60_000;
	/** Frames a file that was jumped to is held at the top. */
	const SETTLE = 20;
	/** A row narrower than this has no button for its menu. */
	const WIDE_ROW = 480;
	/** A file with more changed lines is opened by hand. */
	const LONG = 900;
	/** Room over a file that was gone to. */
	const GAP = 8;
	/** What shows over a change that was gone to: the lines around it. */
	const LEAD = 80;
	/** Nearer than this (in px) a place is where you are. */
	const EDGE = 6;
	/** How long after a move of its own a scroll is not yours. */
	const OWN_MS = 150;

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
	type Filter = 'all' | 'look' | 'changed' | 'said';
	let filter = $state<Filter>('all');
	let current = $state<string | null>(null);
	let query = $state('');
	let kind = $state<FileKind | null>(null);
	let folds = $state<Record<string, boolean>>({});
	/** The file at the top, and how far above it begins. */
	let place: ReviewView['place'] = null;
	/** Where to go back to once there is something to scroll. */
	let back: ReviewView['place'] = null;
	$effect.pre(() => {
		void target;
		const [next, of] = untrack(() => [new Reading(host, path), reviewOf(host, path)]);
		const left = of.view;
		reading = next;
		opened = left?.opened ?? {};
		only = left?.only ?? {};
		near = left?.near ?? {};
		filter = (left?.filter as Filter) ?? 'all';
		folds = left?.folds ?? {};
		query = '';
		kind = null;
		current = left?.current ?? null;
		place = back = left?.place ?? null;
		touched = {};
		return () => {
			of.view = { opened, only, near, filter, folds, current, place };
			next.stop();
		};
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
	let room = $state(0);
	let diffRoom = $state(0);
	const roomy = $derived(large && room >= TREE_ROOM);
	const tree = $derived(roomy && reviewTools.tree);

	type Entry = TreeFile & {
		f: ChangedFile;
		dir: string;
		base: string;
		diff: string;
		lines: number;
	};
	const entries = $derived(
		inTreeOrder(
			(changes?.files ?? []).map((f): Entry => {
				const cut = f.path.lastIndexOf('/') + 1;
				const diff = diffs[f.path] ?? '';
				return {
					f,
					path: f.path,
					kind: kindOf(f.status),
					dir: f.path.slice(0, cut),
					base: f.path.slice(cut),
					diff,
					// NOTE: one without text has nothing but its numbers to compare
					is: review.standing(f.path, diff || `${f.status} ${f.added} ${f.removed}`),
					lines: (f.added ?? 0) + (f.removed ?? 0),
					said: review.remarks.filter((r) => r.path === f.path).length
				};
			})
		)
	);
	/** Remarks on files that are not in the changes any more. */
	const lost = $derived(
		changes ? review.remarks.filter((r) => !changes.files.some((f) => f.path === r.path)).length : 0
	);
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
	const picks = $derived(
		FILTERS.filter((x) => x.id === 'all' || (counts[x.id] && counts[x.id] < entries.length))
	);
	$effect(() => {
		// NOTE: the last one seen would leave an empty list behind
		if (changes && filter !== 'all' && !counts[filter]) filter = 'all';
	});
	// NOTE: what is typed and picked in the tree holds only while it is there
	const narrowed = $derived.by(() => {
		if (!large) return entries;
		const some = entries.filter(FILTERS.find((x) => x.id === filter)!.has);
		return tree ? some.filter((e) => pathHas(e.path, query)) : some;
	});
	const kinds = $derived.by(() => {
		const out = { new: 0, changed: 0, deleted: 0 };
		for (const e of narrowed) out[e.kind]++;
		return out;
	});
	const ofKind = $derived(tree && kind && kinds[kind] ? kind : null);
	const listed = $derived(ofKind ? narrowed.filter((e) => e.kind === ofKind) : narrowed);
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

	const splits = $derived(diffRoom >= (large ? SPLIT_LEAST : SPLIT_ROOM));
	const split = $derived(
		splits && layout.now.diff !== 'one' && (layout.now.diff === 'two' || diffRoom >= SPLIT_ROOM)
	);
	const wrap = $derived(prefs.codeWrap || layout.now.diffwrap === 'wrap');

	// What is open: with room every file that is not seen yet, else none.
	/** Its machine gives files whole: lines around the changes, and what was cut off. */
	const more = $derived(review.around.able);
	const canOpen = (e: Entry) => Boolean(e.diff) || (more && Boolean(changes?.truncated));
	const isOpen = (e: Entry) =>
		canOpen(e) &&
		(opened[e.path] ??
			(roomy && Boolean(e.diff) && e.is !== 'seen' && e.lines <= LONG && !isGenerated(e.path)));
	const anyOpen = $derived(listed.some(isOpen));
	const setAll = (open: boolean) =>
		(opened = Object.fromEntries(listed.map((e) => [e.path, open])));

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
	const row = (file: string) =>
		scroller?.querySelector<HTMLElement>(`[data-file="${CSS.escape(file)}"]`) ?? null;
	const gap = $derived(large ? GAP : 0);
	async function go(e: Entry | undefined, open = true) {
		if (!e) return;
		current = e.path;
		// NOTE: one that is open by itself here stays folded beside the chat
		if (open && canOpen(e) && !isOpen(e)) opened[e.path] = true;
		await bring(() => row(e.path), gap);
	}
	let bringing = 0;
	/** Until when a scroll is the review's own doing. */
	let own = 0;
	const offOf = (el: HTMLElement, box: HTMLElement) =>
		el.getBoundingClientRect().top - box.getBoundingClientRect().top;
	/** Brings something to `off` from the top, and keeps it there until the list is still. */
	async function bring(find: () => HTMLElement | null, off: number) {
		const mine = ++bringing;
		await tick();
		// NOTE: diffs above it are built as they come near, and push it away again
		for (let n = 0; n < SETTLE; n++) {
			if (!scroller || mine !== bringing) return;
			own = performance.now() + OWN_MS;
			const el = find();
			const by = el ? offOf(el, scroller) - off : 1;
			if (el && Math.abs(by) >= 1) scroller.scrollTop += by;
			else if (el && n > 2) return;
			await new Promise(requestAnimationFrame);
		}
	}
	function onscroll() {
		if (!scroller || back) return;
		const { left, top } = scroller.getBoundingClientRect();
		const el = document
			.elementFromPoint(left + 24, top + gap + 6)
			?.closest<HTMLElement>('[data-file]');
		if (!el || !scroller.contains(el)) return;
		place = { file: el.dataset.file!, off: offOf(el, scroller) };
		if (large && performance.now() > own) current = place.file;
	}
	// Back in a review: where you were in it.
	$effect(() => {
		if (!changes || !review.ready || !scroller || !back) return;
		const to = back;
		back = null;
		if (!untrack(() => review.jump)) void bring(() => row(to.file), to.off);
	});
	// Large and back: the file that was at the top still is.
	let was: boolean | undefined;
	$effect(() => {
		const [now, before] = [large, was];
		was = now;
		if (before === undefined || before === now || !place) return;
		const { file } = place;
		untrack(() => void bring(() => row(file), gap));
	});
	// Fewer files or all of them again: the one you are at stays in view.
	let narrow = '';
	$effect(() => {
		const now = `${query.trim()} ${ofKind} ${filter}`;
		const [first, file] = [!narrow, untrack(() => current)];
		if (now === narrow) return;
		narrow = now;
		if (!first && file && untrack(() => listed.some((e) => e.path === file)))
			untrack(() => void bring(() => row(file), gap));
	});
	/** To the next change, or the one before: a part of a file, or the next file. */
	function change(by: 1 | -1) {
		const box = scroller;
		if (!box) return;
		const head = box.querySelector('[data-file] > header')?.clientHeight ?? 0;
		const line = gap + head;
		const places = [...box.querySelectorAll<HTMLElement>('[data-file], [data-change]')].map(
			(el) => {
				const over = el.hasAttribute('data-change') ? line + LEAD : gap;
				return { el, over, by: offOf(el, box) - over };
			}
		);
		const to = by > 0 ? places.find((p) => p.by > EDGE) : places.findLast((p) => p.by < -EDGE);
		if (!to) return;
		current = to.el.closest<HTMLElement>('[data-file]')!.dataset.file!;
		void bring(() => to.el, to.over);
	}
	const step = (by: 1 | -1) => {
		const i = listed.findIndex((e) => e.path === current);
		void go(listed[i < 0 ? 0 : Math.min(listed.length - 1, Math.max(0, i + by))]);
	};
	const sees = (e: Entry) => e.diff || `${e.f.status} ${e.f.added} ${e.f.removed}`;
	/** Ticks a file; the next one to see takes its place. */
	function tickOff(e: Entry, on = e.is !== 'seen', move = false) {
		const i = listed.indexOf(e);
		const next = [...listed.slice(i + 1), ...listed.slice(0, i)].find((x) => x.is !== 'seen');
		review.look(e.path, sees(e), on);
		opened[e.path] = !on;
		delete only[e.path];
		if (on && move && next) void go(next);
	}

	// A word in all of the changes, also in files that are folded.
	let finding = $state(false);
	let word = $state('');
	let hit = $state(0);
	let field = $state<HTMLInputElement | null>(null);
	let typing: ReturnType<typeof setTimeout> | undefined;
	const needle = $derived(finding ? word.trim().toLowerCase() : '');
	const hits = $derived(
		needle.length > 1
			? listed.flatMap((e) => {
					const { hunks } = review.hunks(e.path, e.diff);
					return foundIn(e.path, reviewTools.blanks ? hunks : withoutBlanks(hunks), needle);
				})
			: []
	);
	const lineOf = (f: Found) =>
		[
			...(row(f.path)?.querySelectorAll<HTMLElement>(`[data-key="${CSS.escape(f.key)}"] code`) ??
				[])
		].at(-1) ?? null;
	function search() {
		finding = true;
		void tick().then(() => {
			field?.focus();
			field?.select();
		});
	}
	function searched() {
		finding = false;
		word = '';
		hit = 0;
	}
	async function toHit(n: number) {
		if (!hits.length || !scroller) return;
		hit = (n + hits.length) % hits.length;
		const at = hits[hit];
		current = at.path;
		opened[at.path] = near[at.path] = true;
		await tick();
		// NOTE: it may be in a part you had seen
		if (!lineOf(at)) only[at.path] = false;
		await bring(() => lineOf(at), scroller.clientHeight * 0.35);
	}
	$effect(() => {
		if (!large && finding) untrack(searched);
	});
	$effect(() => {
		const [box, w, at] = [scroller, needle, hits[hit]];
		if (!box || w.length < 2 || !('highlights' in CSS)) return;
		let frame = 0;
		const mark = () => {
			const lines = [...box.querySelectorAll('[data-key] code')].filter((el) =>
				el.textContent?.toLowerCase().includes(w)
			);
			CSS.highlights.set('chat-find', new Highlight(...lines.flatMap((el) => rangesIn(el, w))));
			const el = at && lineOf(at);
			const range = el && rangesIn(el, w)[at.nth];
			if (range) CSS.highlights.set('chat-found', new Highlight(range));
			else CSS.highlights.delete('chat-found');
		};
		// NOTE: a diff is built as it comes near, and coloured after that
		const observer = new MutationObserver(() => {
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(mark);
		});
		observer.observe(box, { childList: true, subtree: true });
		mark();
		return () => {
			observer.disconnect();
			cancelAnimationFrame(frame);
			CSS.highlights.delete('chat-find');
			CSS.highlights.delete('chat-found');
		};
	});

	let root = $state<HTMLElement | null>(null);
	let over = $state(false);
	/** In a dialog that is open over the review, not the sheet it may be in. */
	const besides = (el: HTMLElement | null) => {
		const dialog = el?.closest?.('[role=dialog]');
		return Boolean(dialog && !dialog.contains(root));
	};
	const inField = (el: HTMLElement | null) =>
		Boolean(el?.closest?.('input, textarea, select, [contenteditable], .xterm')) || besides(el);
	/** Before the page's: large, its search keys are the review's. */
	function onfirst(e: KeyboardEvent) {
		if (!large || e.altKey || !root?.checkVisibility()) return;
		const el = e.target as HTMLElement | null;
		if (e.key === 'Escape') {
			const own = el !== null && (el === field || el.dataset?.testid === 'review-filter');
			// NOTE: out of a field first, then out of the review; the sheet it is in would close
			if (!own && (!sheet || menus.open || inField(el))) return;
			e.preventDefault();
			e.stopImmediatePropagation();
			if (el === field) searched();
			else if (!own) onlarge();
			else if (query) query = '';
			else el.blur();
			return;
		}
		if (e.key === 'f' && (e.ctrlKey || e.metaKey) && !e.shiftKey) {
			// NOTE: a second Ctrl F is the browser's own
			if (el === field || el?.closest?.('.xterm') || besides(el)) return;
			e.preventDefault();
			search();
		} else if (e.key === '/' && !e.ctrlKey && !e.metaKey && roomy) {
			if (inField(el)) return;
			e.preventDefault();
			reviewTools.tree = true;
			void tick().then(() =>
				root?.querySelector<HTMLInputElement>('[data-testid=review-filter]')?.select()
			);
		}
	}
	function onkeydown(e: KeyboardEvent) {
		if (e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented) return;
		const el = e.target as HTMLElement | null;
		if (inField(el)) return;
		if (!large && !over && !root?.contains(el)) return;
		const at = listed.find((x) => x.f.path === current);
		const keys: Record<string, () => void> = {
			j: () => step(1),
			k: () => step(-1),
			n: () => change(1),
			p: () => change(-1),
			v: () => large && at && tickOff(at, undefined, true),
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
		label: e.path,
		groups: [
			[
				...(large
					? [
							{
								id: 'seen',
								label: e.is === 'seen' ? 'Not seen' : 'Seen',
								icon: CheckIcon,
								run: () => tickOff(e)
							}
						]
					: []),
				{
					id: 'about',
					label: 'Say something about this file',
					icon: MessageSquareIcon,
					run: () => {
						opened[e.path] = true;
						aboutFile(e.path);
					}
				}
			],
			[
				...(more && e.kind === 'changed' && canOpen(e)
					? [
							{
								id: 'whole',
								label: review.around.all(e.path) ? 'Only the changes' : 'Show the whole file',
								icon: review.around.all(e.path) ? FoldVerticalIcon : UnfoldVerticalIcon,
								run: () => {
									opened[e.path] = true;
									only[e.path] = false;
									if (review.around.all(e.path)) review.around.less(e.path);
									else review.around.show(e.path, ALL);
								}
							}
						]
					: []),
				...(reveal
					? [
							{
								id: 'reveal',
								label: e.kind === 'deleted' ? 'Show its folder' : 'Show it in its folder',
								about: reveal.about,
								why: reveal.why,
								icon: FolderOpenIcon,
								run: () => reveal.run(e.path)
							}
						]
					: []),
				{ ...copyPath(e.path), icon: CopyIcon }
			]
		]
	});
	onDestroy(() => {
		clearTimeout(typing);
		reading?.stop();
	});
	const begun = $derived(Object.keys(review.looked).length > 0);
	const NAMED = {
		new: 'text-your-turn',
		changed: '',
		deleted: 'text-critical line-through decoration-critical/60'
	} as const;
	const pressed = (on: boolean) => (on ? 'bg-foreground/[0.09] text-foreground' : '');
</script>

<svelte:window onkeydowncapture={onfirst} {onkeydown} />
<svelte:document
	onvisibilitychange={() => {
		if (!stale || document.hidden) return;
		stale = false;
		void reading?.read();
	}}
/>

{#snippet numbers(e: Entry)}
	{@const added = e.f.added ?? (more ? review.around.added(e.f.path) : 0)}
	{#if added === null}<span class="text-muted-foreground">not counted</span>
	{:else if e.f.added === null && !added}<span class="text-muted-foreground">no text</span>
	{:else}
		{#if added || !e.f.removed}<span class="text-your-turn">+{added}</span>{/if}
		{#if e.f.removed}<span class="text-critical">−{e.f.removed}</span>{/if}
	{/if}
{/snippet}

{#snippet reads()}
	{#if watch && !offline}<span
			class="inline-flex shrink-0 items-center gap-1"
			title="A session works in it: read again a moment after each of its steps"
			><i class="size-1.5 animate-pulse rounded-full bg-working"></i> live</span
		>{/if}
{/snippet}

{#snippet sum()}
	<span class="shrink-0 font-mono tabular-nums" title="Since {changes?.base}"
		><span class="text-your-turn">+{total[0]}</span>
		<span class="text-critical">−{total[1]}</span></span
	>
{/snippet}

{#snippet folding(words: boolean)}
	<Button
		variant="ghost"
		size={words ? 'xs' : 'icon-xs'}
		aria-label={anyOpen ? 'Fold every file' : 'Open every file'}
		title={anyOpen ? 'Fold every file' : 'Open every file'}
		data-testid="review-fold"
		onclick={() => setAll(!anyOpen)}
		>{#if anyOpen}<FoldVerticalIcon />{:else}<UnfoldVerticalIcon />{/if}
		{#if words}{anyOpen ? 'Fold all' : 'Open all'}{/if}</Button
	>
{/snippet}

{#snippet tools()}
	<div
		class="flex flex-wrap items-center gap-x-3 gap-y-1 border-b px-2 py-1 text-xs text-muted-foreground"
		role="toolbar"
		aria-label="Review"
		data-testid="review-tools"
	>
		{#if sheet}<Button variant="ghost" size="xs" data-testid="review-back" onclick={onlarge}
				><ArrowLeftIcon /> Back</Button
			>{/if}
		{#if roomy}<Button
				variant="ghost"
				size="icon-xs"
				class={pressed(tree)}
				aria-label="The files beside it"
				aria-pressed={tree}
				title={tree ? 'Hide the files' : 'Show the files'}
				data-testid="review-tree"
				onclick={() => (reviewTools.tree = !reviewTools.tree)}><PanelLeftIcon /></Button
			>{/if}
		<div class="flex flex-wrap items-center gap-0.5" role="group" aria-label="Which files">
			{#each picks as x (x.id)}
				<button
					type="button"
					class="rounded-md px-2 py-0.5 tabular-nums {filter === x.id
						? 'bg-foreground/[0.09] font-medium text-foreground'
						: 'hover:text-foreground'}"
					aria-pressed={filter === x.id}
					onclick={() => (filter = x.id)}
					>{picks.length > 1 ? `${x.name} ${counts[x.id]}` : plural(counts[x.id], 'file')}</button
				>
			{/each}
		</div>
		{@render sum()}
		{@render reads()}
		<span class="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-0.5">
			{#if finding}
				<span
					class="soft-in flex min-w-0 items-center rounded-md border bg-background focus-within:border-ring"
					data-testid="review-find"
				>
					<SearchIcon class="ml-2 size-3.5 shrink-0" />
					<input
						bind:this={field}
						type="text"
						class="h-6 w-40 min-w-0 shrink bg-transparent px-2 text-xs text-foreground outline-none"
						placeholder="Find in the changes"
						aria-label="Find in the changes"
						value={word}
						oninput={(e) => {
							const to = e.currentTarget.value;
							clearTimeout(typing);
							typing = setTimeout(() => {
								word = to;
								void tick().then(() => toHit(0));
							}, 150);
						}}
						onkeydown={(e) => {
							if (e.key === 'Enter') {
								e.preventDefault();
								void toHit(hit + (e.shiftKey ? -1 : 1));
							}
						}}
					/>
					<span class="shrink-0 tabular-nums" role="status" data-testid="review-hits"
						>{needle.length < 2
							? ''
							: hits.length
								? `${Math.min(hit + 1, hits.length)} of ${hits.length}`
								: 'none'}</span
					>
					<Button
						variant="ghost"
						size="icon-xs"
						aria-label="The one before"
						title="The one before (shift enter)"
						disabled={!hits.length}
						onclick={() => toHit(hit - 1)}><ChevronUpIcon /></Button
					>
					<Button
						variant="ghost"
						size="icon-xs"
						aria-label="The next one"
						title="The next one (enter)"
						disabled={!hits.length}
						onclick={() => toHit(hit + 1)}><ChevronDownIcon /></Button
					>
					<Button
						variant="ghost"
						size="icon-xs"
						aria-label="Close the search"
						title="Close (esc)"
						onclick={searched}><XIcon /></Button
					>
				</span>
			{:else}
				<Button
					variant="ghost"
					size="icon-xs"
					aria-label="Find in the changes"
					title="Find in the changes (ctrl f)"
					data-testid="review-search"
					onclick={search}><SearchIcon /></Button
				>
			{/if}
			<Button
				variant="ghost"
				size="icon-xs"
				aria-label="The change before"
				title="The change before (p)"
				onclick={() => change(-1)}><ArrowUpIcon /></Button
			>
			<Button
				variant="ghost"
				size="icon-xs"
				aria-label="The next change"
				title="The next change (n)"
				data-testid="review-next"
				onclick={() => change(1)}><ArrowDownIcon /></Button
			>
			<i class="mx-1 h-4 w-px bg-border"></i>
			{#if splits}<Button
					variant="ghost"
					size="icon-xs"
					class={pressed(split)}
					aria-label="Side by side"
					aria-pressed={split}
					title={split ? 'In one column' : 'Side by side'}
					data-testid="review-split"
					onclick={() =>
						layout.set({ diff: split ? 'one' : diffRoom >= SPLIT_ROOM ? 'room' : 'two' })}
					>{#if split}<ColumnsIcon />{:else}<RowsIcon />{/if}</Button
				>{/if}
			<Button
				variant="ghost"
				size="icon-xs"
				class={pressed(wrap || split)}
				aria-label="Wrap long lines"
				aria-pressed={wrap || split}
				disabled={split || prefs.codeWrap}
				title={split
					? 'Side by side they always wrap'
					: prefs.codeWrap
						? 'Code wraps everywhere: Settings, Appearance'
						: wrap
							? 'Long lines scroll'
							: 'Wrap long lines'}
				data-testid="review-wrap"
				onclick={() => layout.set({ diffwrap: wrap ? 'scroll' : 'wrap' })}><WrapTextIcon /></Button
			>
			<Button
				variant="ghost"
				size="icon-xs"
				class={pressed(!reviewTools.blanks)}
				aria-label="Leave out changes of spaces only"
				aria-pressed={!reviewTools.blanks}
				title={reviewTools.blanks
					? 'Leave out changes of spaces only'
					: 'Show changes of spaces too'}
				data-testid="review-blanks"
				onclick={() => (reviewTools.blanks = !reviewTools.blanks)}><PilcrowIcon /></Button
			>
			{@render folding(false)}
		</span>
	</div>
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
		{#if large}{@render tools()}{/if}
		{#if reading?.error}<p class="border-b px-3 py-1.5 text-xs text-critical" role="alert">
				{reading.error}
			</p>{/if}
		{#if changes.truncated}<p class="border-b bg-warning/10 px-3 py-1.5 text-xs">
				{more
					? 'The changes are more than 512 kB: what does not show its lines is read when you open it.'
					: 'There is more than is shown: the diff is cut at 512 kB, and large new files are listed without their content.'}
			</p>{/if}
		<div class="flex min-h-0 flex-1">
			{#if tree}
				<ReviewTree
					files={listed}
					{current}
					{kinds}
					bind:query
					bind:kind={() => ofKind, (to) => (kind = to)}
					bind:folds
					{menuOf}
					ongo={(e) => go(e, e.is !== 'seen')}
				/>
			{/if}
			<div
				bind:this={scroller}
				bind:clientWidth={diffRoom}
				{onscroll}
				class={cn(
					'min-w-0 flex-1 overflow-y-auto',
					// NOTE: padding on top would show what scrolls by over a file's head
					large && 'flex flex-col gap-3 bg-muted/30 px-2 *:first:mt-2'
				)}
				data-testid="review-diffs"
			>
				{#if !large}
					<div
						class="flex h-7 items-center gap-2 border-b pr-3 pl-1 text-xs text-muted-foreground"
						data-testid="review-columns"
					>
						{@render folding(true)}
						{@render reads()}
						<span class="ml-auto">{@render sum()}</span>
					</div>
				{/if}
				{#each listed as e (e.path)}
					{@const since = e.is === 'changed' && e.diff ? review.since(e.path, e.diff) : null}
					{@const part = Boolean(since?.fresh.size) && (only[e.path] ?? large)}
					{@const at = fresh(e.path)}
					{@const on = isOpen(e)}
					<article
						class={large ? 'shrink-0 rounded-md border bg-background' : 'border-b'}
						data-file={e.path}
					>
						<header
							class={cn(
								'sticky top-0 z-[5] flex min-h-8 min-w-0 items-center gap-2 bg-background pr-2 pl-2',
								large && 'min-h-9 rounded-md bg-card',
								on && 'rounded-b-none border-b',
								current === e.path && (large || over) && 'shadow-[inset_2px_0_0_var(--foreground)]'
							)}
							{@attach contextMenu(menuOf(e))}
						>
							<button
								type="button"
								class="flex min-w-0 flex-1 items-center gap-1.5 self-stretch text-left text-[0.8125rem]"
								aria-expanded={on}
								disabled={!canOpen(e)}
								title={canOpen(e) ? e.path : `${e.path}\nNo text to show for this file`}
								onclick={() => {
									current = e.path;
									opened[e.path] = !on;
								}}
							>
								<ChevronRightIcon
									class={cn(
										'size-3.5 shrink-0 text-muted-foreground transition-transform',
										on && 'rotate-90',
										!canOpen(e) && 'opacity-0'
									)}
								/>
								<FileMark kind={e.kind} />
								<span
									class={cn(
										'flex min-w-0 items-baseline',
										large && e.is === 'seen' && 'opacity-60'
									)}
								>
									{#if large}<span
											class="min-w-0 shrink-[999] truncate text-xs text-muted-foreground [direction:rtl]"
											><bdi>{e.dir}</bdi></span
										><span class={cn('min-w-0 truncate font-medium', NAMED[e.kind])}>{e.base}</span>
									{:else}<span class={cn('min-w-0 truncate font-medium', NAMED[e.kind])}
											>{e.base}</span
										><span
											class="ml-1.5 min-w-0 shrink-[999] truncate text-xs text-muted-foreground [direction:rtl]"
											><bdi>{e.dir.slice(0, -1)}</bdi></span
										>{/if}
								</span>
								{#if at}<span
										class="inline-flex shrink-0 items-center gap-1 text-xs text-working"
										data-testid="changed-now"
										title="Changed just now"
										><i class="size-1.5 rounded-full bg-working"></i>{fmtDuration(
											Math.max(0, live.now - live.skew - at)
										)}</span
									>
								{:else if !large && e.is === 'changed'}<i
										class="size-1.5 shrink-0 rounded-full bg-working"
										role="img"
										aria-label="Changed since you saw it"
										title="Changed since you saw it"
									></i>{/if}
							</button>
							{#if e.said}<span class="flex items-center gap-0.5 text-xs text-muted-foreground"
									><MessageSquareIcon class="size-3" />{e.said}</span
								>{/if}
							<span class="shrink-0 font-mono text-xs tabular-nums">{@render numbers(e)}</span>
							<!-- NOTE: beside the chat it is left to the right click; a finger has none -->
							<span class={large ? '' : 'hidden pointer-coarse:block'}
								><MoreButton label="Actions for {e.base}" menu={menuOf(e)} /></span
							>
							{#if large}<label
									class="flex shrink-0 cursor-pointer items-center gap-1.5 self-stretch text-xs text-muted-foreground"
									title={e.is === 'changed'
										? 'Changed since you saw it. Seen (v)'
										: 'Seen (v): it comes back when the file changes again'}
								>
									<Checkbox
										bind:checked={
											() => e.is === 'seen',
											() => {
												current = e.path;
												tickOff(e, undefined, roomy);
											}
										}
										bind:indeterminate={() => e.is === 'changed', () => {}}
										class={cn(
											// NOTE: its own click area is wider than the column, and would scroll the list
											'after:-inset-x-2',
											e.is === 'changed' ? 'border-working text-working' : 'border-foreground/30'
										)}
										aria-label="{e.base}: seen"
										data-testid="review-seen"
										data-is={e.is}
									/>
									{#if room >= WIDE_ROW}Seen{/if}
								</label>{/if}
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
											Math.max(0, live.now - live.skew - review.looked[e.path].at)
										)} ago
									</span>
									{#if since.fresh.size}<button
											type="button"
											class="text-muted-foreground underline underline-offset-2 hover:text-foreground"
											onclick={() => (only[e.path] = !part)}
											>{part ? 'Show the whole change' : 'Only what is new'}</button
										>{/if}
								</p>
							{/if}
							{#if near[e.path]}
								<FileDiff
									version={sees(e)}
									{more}
									path={e.path}
									diff={e.diff}
									{review}
									{since}
									only={part}
									split={split && Boolean(e.f.removed) && Boolean(e.f.added)}
									{wrap}
									blanks={!large || reviewTools.blanks}
								/>
							{:else}
								<div
									style:height="{Math.min(60, e.lines + 6) * 1.125}rem"
									{@attach watchNear(e.path)}
								></div>
							{/if}
						{/if}
					</article>
				{/each}
				{#if large}
					{#if !listed.length}<p class="px-2 text-sm text-muted-foreground">
							No changed file has that.
						</p>{/if}
					<p class="px-2 pb-3 text-xs text-muted-foreground pointer-coarse:hidden">
						j k next and previous file · n p next and previous change · v seen · o open · r say
						something · / filter files · ctrl f find{sheet ? '' : ' · esc back to the chat'}
					</p>
				{/if}
			</div>
		</div>
		<footer class="flex flex-wrap items-center gap-2 border-t bg-muted/30 px-3 py-1.5 text-xs">
			{#if large}
				<span
					class="flex items-center gap-2 text-muted-foreground tabular-nums"
					data-testid="review-progress"
				>
					<span class="h-1.5 w-16 overflow-hidden rounded-full bg-foreground/10"
						><i
							class="block h-full rounded-full bg-your-turn transition-[width] duration-300"
							style:width="{(100 * seen) / entries.length}%"
						></i></span
					>
					{seen} of {entries.length} seen
				</span>
			{:else}
				<Button
					variant="outline"
					size="xs"
					title="Go through it file by file, with the page to itself"
					data-testid="review-start"
					onclick={onlarge}
					><ListTreeIcon /> Review{#if begun}<span class="text-muted-foreground tabular-nums"
							>{seen}/{entries.length}</span
						>{/if}</Button
				>
			{/if}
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
				{@render end?.({ seen: begun && seen === entries.length && !waiting })}
			</span>
		</footer>
	{/if}
</section>
