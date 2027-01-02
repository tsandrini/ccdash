<script lang="ts">
	// The progress feed as a timeline, a page at a time from the hub, with a
	// search over it and a range: days newest first, each entry on a
	// rail with its time, title, the rest of its first lines (the whole
	// entry unfolds in place), the issue it is on with that issue's state,
	// the session that logged it and the project.
	import { fetchProgress } from '#lib/api/index.js';
	import type { Entry } from '#lib/api/types.js';
	import SearchBox from '#lib/components/data-table/SearchBox.svelte';
	import ShowMore from '#lib/components/data-table/ShowMore.svelte';
	import TimeRangePicker from '#lib/components/time-range/TimeRangePicker.svelte';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { searchWords } from '#lib/match.js';
	import { dayKey, dayName } from '#lib/notes.js';
	import Timeline from './timeline/Timeline.svelte';
	import { Paged } from '#lib/paged.svelte.js';
	import { rangeOf, rangeQuery } from '#lib/time-range.js';

	let { ws, project }: { ws: string; project: string | null } = $props();

	/** Entries of a page. */
	const PAGE = 50;
	let search = $state('');
	let from = $state('');
	let to = $state('');
	const progress = new Paged({
		read: () => ({
			limit: PAGE,
			q: search.trim() || undefined,
			workspace: ws,
			project: project === null ? undefined : `${ws}/${project}`,
			...rangeQuery(rangeOf({ from, to }))
		}),
		fetch: fetchProgress,
		key: (e) => e.slug,
		needs: 'notes:read',
		notes: true
	});
	const words = $derived(searchWords(search));
	const filtered = $derived(Boolean(search.trim() || from));

	/** A day of the feed; `whole` when no entry of it is still to be read. */
	type Day = {
		key: string;
		day: string;
		items: Entry[];
		whole: boolean;
		issues: number;
		sessions: number;
	};

	const days = $derived.by(() => {
		const out: Day[] = [];
		for (const e of progress.items) {
			const key = dayKey(e.logged_at);
			const last = out.at(-1);
			if (last && last.key === key) last.items.push(e);
			else
				out.push({
					key,
					day: dayName(e.logged_at, live.now),
					items: [e],
					whole: true,
					issues: 0,
					sessions: 0
				});
		}
		const last = out.at(-1);
		if (last) last.whole = !progress.left;
		for (const d of out) {
			d.issues = new Set(d.items.flatMap((e) => (e.issue ? [e.issue] : []))).size;
			d.sessions = new Set(d.items.flatMap((e) => (e.by ? [e.by.session] : []))).size;
		}
		return out;
	});
</script>

<div class="mb-3 flex flex-wrap items-center gap-2">
	<SearchBox bind:value={search} hint="Search the progress" />
	<TimeRangePicker bind:from bind:to title="When the entries were logged" />
	{#if progress.answer}
		<span
			class="ml-auto text-xs text-muted-foreground tabular-nums"
			role="status"
			data-testid="progress-count"
			>{plural(progress.total, 'entry', 'entries')}{filtered ? ' found' : ''}</span
		>
	{/if}
</div>
{#if progress.error}
	<p class="mb-3 text-sm text-critical" role="alert">{progress.error}</p>
{:else if !progress.answer}
	<p class="text-sm text-muted-foreground">Loading…</p>
{:else if !progress.total}
	<p class="text-sm text-muted-foreground">
		{filtered ? 'No entry passes the filters.' : 'No progress logged yet.'}
	</p>
{/if}
<div
	class="flex flex-col gap-5 transition-opacity"
	class:opacity-60={progress.loading && progress.answer}
	data-testid="progress-feed"
>
	<Timeline {ws} {days} {words} showProject={project === null} />
	<ShowMore
		left={progress.left}
		busy={progress.adding}
		label="Show older"
		onclick={() => progress.more()}
	/>
</div>
