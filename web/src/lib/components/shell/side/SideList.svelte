<script lang="ts">
	// The sessions in the pane, open and earlier ones as one list: what is
	// in which state on top, a search over all of them, the list in the
	// layout this device picked, and at the foot the picker.
	import { flip } from 'svelte/animate';
	import { motion } from '#lib/motion.svelte.js';
	import { onDestroy } from 'svelte';
	import { fetchPast, type PastQuery } from '#lib/api/index.js';
	import type { PastSession } from '#lib/api/types.js';
	import SearchBox from '#lib/components/data-table/SearchBox.svelte';
	import { layout as pageLayout } from '#lib/layout.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { searchWords } from '#lib/match.js';
	import { Paged } from '#lib/paged.svelte.js';
	import { marks } from '#lib/past.js';
	import { scope } from '#lib/scope.svelte.js';
	import {
		adopt,
		byAttention,
		byProject,
		byTime,
		countTurn,
		fromMatch,
		inTurn,
		matches,
		type Turn
	} from '#lib/side-list.js';
	import { openRows, pastRow } from '#lib/side-rows.js';
	import { side } from '#lib/side.svelte.js';
	import { cn } from '#lib/utils.js';
	import Mark from './Mark.svelte';
	import Row from './Row.svelte';
	import type { Find } from './Said.svelte';
	import Section from './Section.svelte';
	import View from './View.svelte';
	import { monitor } from '#lib/monitor.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import PaneButton from '../PaneButton.svelte';
	import PanePin from '../PanePin.svelte';

	/** `page`: it is a phone's page, whose bar has the title already. */
	let { page = false }: { page?: boolean } = $props();

	/** Earlier sessions read at first, and with every "more"; matches read of a search. */
	const PAGE = 100;
	const MATCHES = 50;
	/** How long the hub takes to have read the transcript of a session that ended. */
	const INDEXED_MS = 10_000;

	const query = $derived(side.query);
	const own = $derived(!page && !shell.phone && pageLayout.now.scope === 'side');
	/** Only the sessions in this state. */
	let only = $state<Turn | null>(null);

	const words = $derived(searchWords(query));
	const asked = (limit: number, more: Partial<PastQuery> = {}): PastQuery & { limit: number } => ({
		limit,
		own: 'true',
		...scope.params(),
		...more
	});
	const options = {
		fetch: fetchPast,
		key: (s: PastSession) => s.id,
		needs: 'sessions:read' as const
	};
	const earlier = new Paged({ ...options, read: () => asked(PAGE, { order_by: 'prompted' }) });
	const found = new Paged({
		...options,
		read: () => (words.length ? asked(MATCHES, { q: query.trim() }) : null)
	});
	const ofProject = {
		...options,
		ask: (limit: number, project: string) => asked(limit, { order_by: 'prompted', project })
	};
	/** What the search found with all of its words: one of them alone is no find here. */
	const hits = $derived(found.answer?.matched === 'any' ? [] : found.items);

	// what ended is an earlier session once the hub has read its transcript
	const openIds = $derived(
		live.ready
			? live.list
					.filter((s) => s.activity !== 'gone')
					.map((s) => s.id)
					.sort()
					.join()
			: null
	);
	let seen: string | null = null;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let late = false;
	function readAgain() {
		// NOTE: one that is due stays, else it would never be where sessions come and go all the time
		late = timer !== undefined;
		timer ??= setTimeout(() => {
			timer = undefined;
			void earlier.reload(true);
			if (late) readAgain();
		}, INDEXED_MS);
	}
	$effect(() => {
		if (openIds === null || openIds === seen) return;
		if (seen !== null) readAgain();
		seen = openIds;
	});
	onDestroy(() => clearTimeout(timer));

	const read = $derived(new Set(earlier.items.map((s) => s.id)));
	/** What the live list has a row of, or stands for. */
	const now = $derived.by(() => {
		// NOTE: a hub that gets no transcripts has no earlier sessions of its own to list
		const told = (earlier.answer?.indexed ?? 0) > 0;
		const rows = openRows(
			live.list.filter((s) => scope.covers(s)),
			(s) => s.launched || !told || live.now - s.activity_since < 3 * INDEXED_MS
		);
		const ids = [
			...rows.flatMap((r) => [r.id, ...r.kids.map((k) => k.id)]),
			...live.list.flatMap((s) => (s.activity === 'gone' ? [] : [s.id, s.continues ?? s.id]))
		];
		return { rows, ids: new Set(ids) };
	});
	const rows = $derived.by(() => {
		const past = new Map([...earlier.items, ...hits].map((s) => [s.id, s] as const));
		return adopt(now.rows, [...past.values()].filter((s) => !now.ids.has(s.id)).map(pastRow));
	});
	const find: Find = $derived({
		words,
		said: new Map(
			hits.map((s) => {
				const hit = s.snippets.find((x) => x.role !== 'title');
				return [s.id, hit && fromMatch(marks(hit.snippet))] as const;
			})
		)
	});
	const listed = $derived(
		rows.filter(
			(r) =>
				(!only || inTurn(r, only)) &&
				(!words.length ||
					matches(r, words) ||
					find.said.has(r.id) ||
					r.kids.some((k) => find.said.has(k.id)))
		)
	);
	/** All that matches is shown, with nothing folded. */
	const picking = $derived(words.length > 0 || only !== null);

	const layout = $derived(side.layout);
	const projects = $derived(
		layout === 'projects'
			? byProject(
					listed,
					picking ? [] : (earlier.answer?.facets.projects ?? []),
					picking ? [] : earlier.items
				)
			: []
	);
	const parts = $derived(
		layout === 'recent'
			? byTime(listed, live.now)
			: layout === 'attention'
				? byAttention(listed)
				: []
	);

	const COUNTERS: [Turn, string][] = [
		['permission', 'ask for permission'],
		['your_turn', 'wait for you'],
		['working', 'work']
	];
	const counts = $derived(
		COUNTERS.map(([turn, does]) => ({ turn, does, n: countTurn(rows, turn) }))
	);
	const many = $derived(counts.filter((c) => c.n).length > 1);
	// the last one in the state picked is gone: all of them again
	$effect(() => {
		if (only && !counts.some((c) => c.turn === only && c.n)) only = null;
	});

	let list = $state<HTMLElement | null>(null);
	let shown = '';
	$effect(() => {
		const now = [layout, query, only].join();
		if (shown && shown !== now) list?.scrollTo({ top: 0 });
		shown = now;
	});
	// back on a phone's list: where it was, once enough of it is read
	let back = page ? side.top : 0;
	$effect(() => {
		void rows;
		if (!list || !back || list.scrollHeight - list.clientHeight < back) return;
		list.scrollTo({ top: back });
		back = 0;
	});
	const error = $derived(earlier.error || found.error);
</script>

<div class={cn('flex shrink-0 items-center gap-1 pr-1.5 pl-4', !page && 'h-11')}>
	<h2
		class={cn(
			'min-w-0 truncate text-base font-semibold',
			page && 'sr-only',
			// NOTE: the rail says it too; the counts are worth more where both do not fit
			many && '@max-[17rem]/pane:sr-only'
		)}
	>
		Sessions
	</h2>
	<span class={cn('flex-1', many && '@max-[17rem]/pane:hidden')}></span>
	{#each counts as { turn, does, n } (turn)}
		{#if n}
			<button
				type="button"
				class={cn(
					'flex items-center gap-1 rounded-full px-1.5 py-0.5 text-xs font-medium tabular-nums hover:bg-sidebar-foreground/8 pointer-coarse:py-1.5',
					only === turn && 'bg-sidebar-foreground/12 hover:bg-sidebar-foreground/12'
				)}
				aria-pressed={only === turn}
				aria-label="{n} {does}"
				title={only === turn ? 'Show all sessions' : `${n} ${does}: show only these`}
				data-testid="side-count-{turn}"
				onclick={() => (only = only === turn ? null : turn)}
				><Mark {turn} running small />{n}</button
			>
		{/if}
	{/each}
	{#if own}
		<span class={cn('hidden flex-1', many && '@max-[17rem]/pane:block')}></span>
		<PanePin /><PaneButton />
	{/if}
</div>
<div class="flex shrink-0 px-2 pb-1.5">
	<SearchBox
		bind:value={side.query}
		hint={own && monitor.shape === 'upright' ? 'Search sessions' : 'Search titles and chats'}
		beyond={own}
		class="w-full sm:max-w-none"
		yields
	/>
</div>
<nav
	bind:this={list}
	onscroll={() => page && !back && (side.top = list?.scrollTop ?? 0)}
	ontouchstart={() => (back = 0)}
	class="flex min-h-0 flex-1 flex-col overflow-y-auto px-2 pb-2"
	aria-label="Sessions"
	data-testid="side-sessions"
>
	{#each projects as project (project.key)}
		<Section {project} {find} {picking} earlier={ofProject} {read} listed={now.ids} />
	{/each}
	{#each parts as part (part.name)}
		<h3 class="sticky top-0 z-10 bg-sidebar px-2.5 pt-2 pb-1 text-xs text-muted-foreground">
			{part.name}
		</h3>
		{#each part.rows as row (row.id)}<div animate:flip={{ duration: motion.ms(180) }}>
				<Row {row} where {find} />
			</div>{/each}
	{/each}
	{#if words.length ? hits.length && found.left : layout !== 'projects' && !only && earlier.left}
		{@const paged = words.length ? found : earlier}
		<button
			type="button"
			class="rounded-md py-[3px] pr-2.5 pl-8 text-left text-xs text-muted-foreground hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground pointer-coarse:py-2"
			disabled={paged.adding}
			onclick={() => paged.more()}>{paged.left} {words.length ? 'more found' : 'earlier'}</button
		>
	{/if}
	{#if error}
		<p class="px-2.5 py-2 text-xs text-critical" role="alert">{error}</p>
	{:else if !projects.length && !parts.length && live.ready && !earlier.loading && !found.loading}
		<p class="px-2.5 py-2 text-xs text-muted-foreground">
			{picking ? 'No session matches.' : 'No sessions yet.'}
		</p>
	{/if}
</nav>
<View />
