<script lang="ts">
	// One file's change: in one column or side by side, in the colours of
	// its language, with what differs inside a line marked and what is new
	// since you last looked at it on the edge. A click on a line's number, or
	// a drag over several, is a remark on them.
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { copyAndSay } from '#lib/copied.js';
	import { plural } from '#lib/format.js';
	import { highlight, splitLines } from '#lib/highlight.js';
	import type { Menu } from '#lib/menu.js';
	import DownIcon from '@lucide/svelte/icons/chevrons-down';
	import UpIcon from '@lucide/svelte/icons/chevrons-up';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square-plus';
	import UnfoldIcon from '@lucide/svelte/icons/unfold-vertical';
	import { gapsOf, mayGoOn, restOf, STEP, type Range } from '#lib/review-around.js';
	import { standingOf } from '#lib/review-message.js';
	import {
		hunksOf,
		inside,
		marked,
		placeOf,
		rowKey,
		sideBySide,
		withoutBlanks,
		type Hunk,
		type Remark,
		type Row,
		type Since
	} from '#lib/review.js';
	import type { Review } from '#lib/review.svelte.js';
	import { remarkField } from './field.js';
	import RemarkBox from './RemarkBox.svelte';
	import RemarkCard from './RemarkCard.svelte';

	let {
		path,
		diff,
		version,
		more = false,
		review,
		since = null,
		only = false,
		split = false,
		wrap = true,
		blanks = true
	}: {
		path: string;
		/** Its changes; empty for a file whose part was cut off. */
		diff: string;
		/** Another one when the file changed. */
		version: string;
		/** Lines around the changes can be asked for. */
		more?: boolean;
		review: Review;
		/** What is new in it since you looked. */
		since?: Since | null;
		/** Only the parts with something new. */
		only?: boolean;
		split?: boolean;
		wrap?: boolean;
		/** A line that only differs in its spaces counts as changed. */
		blanks?: boolean;
	} = $props();

	const field = remarkField();
	const shown = $derived(review.hunks(path, diff));
	const all = $derived(blanks ? shown.hunks : withoutBlanks(shown.hunks));
	const gaps = $derived(new Map(gapsOf(all).map((gap, i) => [all[i], gap])));
	$effect(() => {
		if (more && (!diff || review.around.shown(path).length || review.said(path).length))
			void review.around.want(path, version);
	});
	const why = $derived(review.around.why(path));
	const show = (range: Range) => review.around.show(path, range);
	const rows = $derived(all.flatMap((h) => h.rows));
	const isFresh = (r: Row | null) => Boolean(r && r.kind !== 'same' && since?.fresh.has(rowKey(r)));
	const hunks = $derived(only && since ? all.filter((h) => h.rows.some(isFresh)) : all);
	const spans = $derived(new Map(all.flatMap((h) => [...inside(h.rows)])));

	/** A component's file is markup and script: the lines say which. */
	function langOf(h: Hunk): string | null {
		const name = path.split('/').pop() ?? '';
		if (/^(Docker|Make)file$/i.test(name)) return name.toLowerCase();
		if (name.endsWith('.lock')) return name === 'flake.lock' ? 'json' : 'toml';
		const ext = name.includes('.') ? name.split('.').pop()! : null;
		if (ext !== 'svelte' && ext !== 'vue' && ext !== 'astro') return ext;
		const tags = h.rows.filter((r) => /^\s*(<|\/?>|\{[#:/@]|[\w:-]+="|[\w:-]+=\{)/.test(r.text));
		return tags.length * 6 > h.rows.length ? ext : 'ts';
	}
	// NOTE: by number and text, so what stays keeps its colours when more comes
	const named = (r: Row) => `${rowKey(r)} ${r.text}`;
	let coloured = $state.raw(new Map<string, string>());
	$effect(() => {
		let stale = false;
		const [now, of] = [all, langOf];
		void Promise.all(
			now.flatMap((h) =>
				(['old', 'now'] as const).map(async (side) => {
					const lines = h.rows.filter((r) => r[side] !== null);
					const html = await highlight(lines.map((r) => r.text).join('\n'), of(h));
					const cut = html === null ? [] : splitLines(html);
					return cut.length === lines.length
						? lines.map((r, i): [string, string] => [named(r), cut[i]])
						: [];
				})
			)
		).then((found) => {
			if (!stale) coloured = new Map(found.flat());
		});
		return () => (stale = true);
	});
	const plain = (text: string) =>
		text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');
	const html = (r: Row) => marked(coloured.get(named(r)) ?? plain(r.text), spans.get(r) ?? []);

	// Remarks, by the line they stand under.
	const mine = $derived(review.remarks.filter((r) => r.path === path));
	const placeIn = (r: Omit<Remark, 'id' | 'at' | 'sent'>) => {
		if (r.old === undefined) return placeOf(r, rows);
		const last = r.old + r.code.split('\n').length - 1;
		return rows.find((x) => x.kind === 'same' && x.old === last)?.now ?? null;
	};
	const placed = $derived(mine.map((r) => ({ r, at: placeIn(r) })));
	const above = $derived(placed.filter((p) => p.at === null));
	const under = (r: Row | null) =>
		r
			? placed.filter(
					(p) => p.at !== null && p.at === r[p.r.side] && !(r.kind === 'same' && p.r.side === 'old')
				)
			: [];

	/** The remark being written here; the review keeps it. */
	const draft = $derived(review.writing[path] ?? null);
	const draftAt = $derived(draft ? placeIn(draft) : null);
	const draftUnder = (r: Row | null) =>
		Boolean(
			r &&
			draft &&
			draftAt !== null &&
			r[draft.side] === draftAt &&
			!(r.kind === 'same' && draft.side === 'old')
		);

	// Picking lines by their numbers.
	let from = $state.raw<Row | null>(null);
	let to = $state.raw<Row | null>(null);
	let root = $state<HTMLElement | null>(null);
	const at = (key: string | undefined) => rows.find((r) => rowKey(r) === key) ?? null;
	const rowAt = (e: Event) =>
		at((e.target as HTMLElement).closest<HTMLElement>('[data-key]')?.dataset.key);
	const picked = $derived.by((): Row[] => {
		if (!from || !to) return [];
		const [a, b] = [rows.indexOf(from), rows.indexOf(to)].sort((x, y) => x - y);
		if (a < 0) return [];
		const those = rows.slice(a, b + 1);
		if (from.now !== null) return those.filter((r) => r.now !== null);
		// NOTE: what was removed, from the first such line to the last: a remark on it
		// has no place under a line that is still there
		const old = those.filter((r) => r.old !== null);
		return old.slice(
			old.findIndex((r) => r.now === null),
			old.findLastIndex((r) => r.now === null) + 1
		);
	});
	/** The first line of a change: one that did not change is before it. */
	const begins = (r: Row | null, before: { left: Row | null; right: Row | null } | undefined) =>
		r !== null && r.kind !== 'same' && (!before || (before.left ?? before.right)?.kind === 'same');
	const isPicked = (r: Row | null) => Boolean(r && picked.includes(r));
	const inGit = $derived(new Set(hunksOf(diff).flatMap((h) => h.rows.map(rowKey))));
	function remarkOn(picked: Row[]) {
		const outside = picked.some((r) => !inGit.has(rowKey(r)));
		if (diff && outside && picked.every((r) => r.kind === 'same')) {
			const [{ now, old }] = picked;
			const code = picked.map((r) => r.text).join('\n');
			return review.write({ path, line: now, side: 'now', old: old!, code });
		}
		// NOTE: with changed lines among them it is found again by what the diff has
		const lines = diff ? picked.filter((r) => inGit.has(rowKey(r))) : picked;
		if (!lines.length) return;
		const side = lines[0].now === null ? 'old' : 'now';
		review.write({ path, line: lines[0][side], side, code: lines.map((r) => r.text).join('\n') });
	}
	function down(e: PointerEvent) {
		const el = e.target as HTMLElement;
		// NOTE: a selection stays within the side it began on
		root?.setAttribute('data-side', el.closest<HTMLElement>('[data-half]')?.dataset.half ?? '');
		if (e.button !== 0 || !el.closest('[data-number]')) return;
		e.preventDefault();
		el.releasePointerCapture?.(e.pointerId);
		from = to = rowAt(e);
	}
	function done() {
		if (!from) return;
		remarkOn(picked);
		from = to = null;
	}

	/** The line a menu was asked on. */
	let asked: Row | null = null;
	function lineMenu(): Menu | null {
		const r = asked;
		if (!r) return null;
		const n = r.now ?? r.old;
		return {
			label: `${path}:${n}`,
			groups: [
				[
					{
						id: 'remark',
						label: 'Say something about this line',
						icon: MessageSquareIcon,
						run: () => remarkOn([r])
					}
				],
				[
					{
						id: 'copy',
						label: 'Copy the line',
						icon: CopyIcon,
						run: () => void copyAndSay(r.text, 'Line')
					},
					{
						id: 'copy-place',
						label: 'Copy its place',
						about: `${path}:${n}`,
						icon: CopyIcon,
						run: () => void copyAndSay(`${path}:${n}`, 'Place')
					}
				]
			]
		};
	}
</script>

<svelte:window onpointerup={done} />

<!-- What is left out between two parts, and the buttons that bring it. -->
{#snippet bar(gap: Range | null, n: number | null, about: string, down: boolean, up = true)}
	<div class="gap" title={about || undefined}>
		{#if more && gap}
			<span class="steps">
				{#if n !== null && n <= STEP}
					<button
						type="button"
						aria-label="Show {plural(n, 'line')}"
						title="Show {plural(n, 'line')}"
						onclick={() => show(gap)}><UnfoldIcon class="size-3.5" /></button
					>
				{:else}
					{#if down}<button
							type="button"
							aria-label="{STEP} more lines down"
							title="{STEP} more lines after what is above"
							onclick={() => show([gap[0], gap[0] + STEP - 1])}
							><DownIcon class="size-3.5" /></button
						>{/if}
					{#if up}<button
							type="button"
							aria-label="{STEP} more lines up"
							title="{STEP} more lines before what is below"
							onclick={() => show([gap[1] - STEP + 1, gap[1]])}><UpIcon class="size-3.5" /></button
						>{/if}
				{/if}
			</span>
			<button type="button" class="count" title="Show all of them" onclick={() => show(gap)}
				>{n === null ? 'The rest of the file' : plural(n, 'line')}</button
			>
		{:else}
			<span class="shrink-0">{n ? plural(n, 'line') : '⋯'}</span>
		{/if}
		<span class="min-w-0 truncate font-mono">{about}</span>
	</div>
{/snippet}

{#snippet code(r: Row)}
	<!-- eslint-disable-next-line svelte/no-at-html-tags -->
	<code>{@html html(r)}</code>
{/snippet}

{#snippet below(r: Row | null, other: Row | null = null)}
	{@const said = [...under(r), ...(other && other !== r ? under(other) : [])]}
	{@const writing = draftUnder(r) || (other !== r && draftUnder(other))}
	{#if said.length || writing}
		<div class="flex flex-col gap-1.5 border-y bg-muted/40 px-2 py-2">
			{#each said as p (p.r.id)}<RemarkCard remark={p.r} {review} />{/each}
			{#if writing}{@render box()}{/if}
		</div>
	{/if}
{/snippet}

{#snippet box()}
	{#if draft}
		{#key `${draft.side}${draft.line}`}
			<RemarkBox
				text={draft.text}
				about={draft.line === null ? 'About this file…' : 'What about it?'}
				onnote={(text) => review.note(path, text)}
				onsay={(text) => review.say({ ...draft, text }, field?.session?.id ?? null)}
				oncancel={() => review.stop(path)}
			/>
		{/key}
	{/if}
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	bind:this={root}
	class="diff"
	class:wrap={wrap || split}
	data-testid="file-diff"
	onpointerdown={down}
	onpointerover={(e) => {
		if (from) to = rowAt(e) ?? to;
	}}
	oncontextmenucapture={(e) => (asked = rowAt(e))}
	{@attach contextMenu(lineMenu)}
>
	{#if above.length || (draft && draftAt === null)}
		<div class="flex flex-col gap-1.5 border-b bg-muted/40 px-2 py-2">
			{#each above as p (p.r.id)}<RemarkCard
					remark={p.r}
					{review}
					moved={p.r.old === undefined || standingOf(p.r, review.now).is === 'gone'}
				/>{/each}
			{#if draftAt === null}{@render box()}{/if}
		</div>
	{/if}
	{#if why}<p class="gap text-critical" role="status">{why}</p>
	{:else if !diff && !hunks.length}<p class="gap" role="status">Reading it…</p>
	{:else if !hunks.length && !blanks}<p class="gap">Only spaces changed.</p>{/if}
	{#each hunks as h, i (i)}
		{#if h.skipped || h.about || i}{@render bar(
				gaps.get(h) ?? null,
				h.skipped,
				h.about,
				h !== all[0]
			)}{/if}
		{#if split}
			{@const pairs = sideBySide(h.rows)}
			{#each pairs as p, n (n)}
				<div class="pair" data-change={begins(p.left ?? p.right, pairs[n - 1]) || undefined}>
					{#each [p.left, p.right] as r, half (half)}
						<div
							class="line"
							data-half={half}
							data-kind={r ? r.kind : 'none'}
							data-key={r ? rowKey(r) : undefined}
							data-fresh={isFresh(r) || undefined}
							data-picked={isPicked(r) || undefined}
						>
							{#if r}<span class="n" data-number>{half ? r.now : r.old}</span>{@render code(r)}{/if}
						</div>
					{/each}
				</div>
				{@render below(p.left, p.right)}
			{/each}
		{:else}
			{#each h.rows as r, n (rowKey(r))}
				<div
					class="line"
					data-kind={r.kind}
					data-key={rowKey(r)}
					data-change={(r.kind !== 'same' && (h.rows[n - 1]?.kind ?? 'same') === 'same') ||
						undefined}
					data-fresh={isFresh(r) || undefined}
					data-picked={isPicked(r) || undefined}
				>
					<span class="n" data-number>{r.now ?? r.old}</span>{@render code(r)}
				</div>
				{@render below(r)}
			{/each}
		{/if}
	{/each}
	{#if more && diff && hunks.length && hunks.at(-1) === all.at(-1) && (shown.rest ?? mayGoOn(all))}
		{@render bar(restOf(all), shown.rest, '', true, false)}
	{/if}
</div>

<style>
	.diff {
		font-family: var(--font-mono, monospace);
		font-size: 0.75rem;
		line-height: 1.5;
		overflow-x: auto;
	}
	.diff.wrap {
		overflow-x: clip;
	}
	.gap {
		display: flex;
		gap: 0.75rem;
		padding: 0.125rem 0.75rem;
		font-family: var(--font-sans, sans-serif);
		font-size: 0.7rem;
		color: var(--muted-foreground);
		background: color-mix(in oklab, var(--foreground) 4%, transparent);
		user-select: none;
	}
	.gap:has(.steps) {
		align-items: center;
		gap: 0.5rem;
		padding-left: 0;
	}
	.steps {
		display: flex;
		flex: none;
		justify-content: center;
		width: 3.1rem;
	}
	.gap button {
		flex: none;
		border-radius: 0.25rem;
		cursor: pointer;
	}
	.gap button:hover {
		color: var(--foreground);
	}
	.steps button {
		padding: 0.0625rem 0.1875rem;
	}
	.steps button:hover {
		background: color-mix(in oklab, var(--foreground) 10%, transparent);
	}
	.count:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	@media (pointer: coarse) {
		.steps button {
			padding-block: 0.375rem;
		}
	}
	.pair {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
	}
	.pair > .line + .line {
		border-left: 1px solid var(--border);
	}
	.line {
		display: flex;
		min-width: 0;
		min-height: 1.5em;
	}
	.diff:not(.wrap) > .line {
		width: max-content;
		min-width: 100%;
	}
	.pair > .line {
		overflow-x: hidden;
	}
	.line code {
		flex: 1;
		min-width: 0;
		padding: 0 0.75rem 0 0.5rem;
		white-space: pre;
		tab-size: 2;
	}
	.diff.wrap .line code {
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.n {
		position: relative;
		flex: none;
		width: 3.1rem;
		padding-right: 0.5rem;
		text-align: right;
		color: color-mix(in oklab, var(--muted-foreground) 75%, transparent);
		cursor: pointer;
		user-select: none;
		touch-action: pan-y;
	}
	.line:hover > .n::before {
		content: '+';
		position: absolute;
		left: 0.25rem;
		top: 0.1rem;
		width: 1.1rem;
		height: 1.25em;
		line-height: 1.2;
		border-radius: 0.25rem;
		text-align: center;
		color: var(--primary-foreground);
		background: var(--primary);
	}
	[data-kind='add'] {
		background: color-mix(in oklab, var(--your-turn) 11%, transparent);
	}
	[data-kind='del'] {
		background: color-mix(in oklab, var(--critical) 9%, transparent);
	}
	[data-kind='none'] {
		background: color-mix(in oklab, var(--foreground) 3%, transparent);
	}
	[data-fresh] {
		box-shadow: inset 3px 0 0 var(--working);
	}
	[data-kind='add'][data-fresh] {
		background: color-mix(in oklab, var(--your-turn) 20%, transparent);
	}
	[data-kind='del'][data-fresh] {
		background: color-mix(in oklab, var(--critical) 17%, transparent);
	}
	[data-picked] {
		background: color-mix(in oklab, var(--working) 22%, transparent);
	}
	.line code :global(mark) {
		border-radius: 0.15rem;
		color: inherit;
		background: color-mix(in oklab, var(--your-turn) 32%, transparent);
	}
	[data-kind='del'] code :global(mark) {
		background: color-mix(in oklab, var(--critical) 28%, transparent);
	}
	.diff:global([data-side='0']) [data-half='1'],
	.diff:global([data-side='1']) [data-half='0'] {
		user-select: none;
	}
</style>
