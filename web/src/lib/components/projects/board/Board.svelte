<script lang="ts">
	// The issues of a project: what is being worked on, then what is open in
	// a column per priority, a few cards of each, and what was closed this
	// week folded. A card dragged to another column takes its priority. On
	// a phone the columns are under each other, each to be folded.
	import { fade } from 'svelte/transition';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
	import { goto } from '$app/navigation';
	import type { Issue, Priority } from '#lib/api/types.js';
	import SearchBox from '#lib/components/data-table/SearchBox.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { DragList } from '#lib/drag-list.svelte.js';
	import { changeIssue } from '#lib/issue-menu.js';
	import { folded as foldText, hasWords, searchWords } from '#lib/match.js';
	import { motion } from '#lib/motion.svelte.js';
	import { newNoteHref } from '#lib/notes.js';
	import IssueCard from './IssueCard.svelte';
	import IssueLine from './IssueLine.svelte';
	import OnIt from './OnIt.svelte';

	type Part = { id: Priority | 'done'; title: string; list: Issue[] };

	let {
		ws,
		project,
		issues,
		closed,
		showProject
	}: {
		ws: string;
		project: string | null;
		issues: Issue[];
		/** Closed in the last week. */
		closed: Issue[];
		showProject: boolean;
	} = $props();

	/** Cards of a column at first. */
	const FIRST = 8;
	/** Fewer issues than this are looked through faster than filtered. */
	const FEW = 8;
	const PRIORITIES: readonly string[] = ['high', 'normal', 'low'];

	let width = $state(0);
	/** The columns are under each other. */
	const stacked = $derived(width > 0 && width < 42 * 16);

	let search = $state('');
	const words = $derived(searchWords(search));
	const found = (list: Issue[]) =>
		words.length
			? list.filter((i) => hasWords(foldText(`${i.title} ${i.project ?? ''}`), words))
			: list;
	const moved = (i: Issue) => Math.max(i.updated_at, i.last_progress?.updated_at ?? 0);
	const byMove = (a: Issue, b: Issue) => moved(b) - moved(a);

	/** The priority a card was let go over, until the hub's answer has it. */
	let dropped = $state.raw<Record<string, Priority>>({});
	$effect(() => {
		void issues;
		dropped = {};
	});
	const doing = $derived(found(issues.filter((i) => i.in_progress)).sort(byMove));
	const rest = $derived(found(issues.filter((i) => !i.in_progress)).sort(byMove));
	const of = (p: Priority) => rest.filter((i) => (dropped[i.slug] ?? i.priority) === p);
	const parts = $derived<Part[]>([
		{ id: 'high', title: 'High', list: of('high') },
		{ id: 'normal', title: 'Normal', list: of('normal') },
		{ id: 'low', title: 'Low', list: of('low') }
	]);
	const done = $derived<Part>({ id: 'done', title: 'Closed this week', list: found(closed) });

	/** What was unfolded or folded by hand; the rest is as it comes. */
	let open = $state<Record<string, boolean>>({});
	/** The parts shown to their end. */
	let whole = $state<Record<string, boolean>>({});
	const isOpen = (p: Part) =>
		words.length > 0 || (open[p.id] ?? (p.id === 'high' || p.id === 'normal'));
	const cut = (p: Part) => (words.length || whole[p.id] ? p.list : p.list.slice(0, FIRST));

	const drag = new DragList(
		async ({ key, zone, from }) => {
			const issue = issues.find((i) => i.slug === key);
			if (!issue || zone === from) return;
			dropped = { ...dropped, [key]: zone as Priority };
			if (!(await changeIssue(ws, issue, { priority: zone as Priority }))) dropped = {};
		},
		(_, zone) => PRIORITIES.includes(zone)
	);
	const over = (id: string) => drag.now !== null && drag.now.zone === id && drag.now.from !== id;
</script>

{#snippet fold(p: Part)}
	<button
		type="button"
		class="flex w-full items-center gap-1.5 rounded px-1 text-left text-sm font-semibold pointer-coarse:h-10"
		aria-expanded={isOpen(p)}
		onclick={() => (open[p.id] = !isOpen(p))}
	>
		<ChevronRightIcon
			class="size-3.5 text-muted-foreground transition-transform {isOpen(p) ? 'rotate-90' : ''}"
		/>
		<span class={p.id === 'high' && p.list.length ? 'text-permission' : ''}>{p.title}</span>
		<span class="font-normal text-muted-foreground tabular-nums">{p.list.length}</span>
	</button>
{/snippet}

{#snippet more(p: Part)}
	{#if p.list.length > cut(p).length}
		<button
			type="button"
			class="rounded-lg px-2 py-1 text-left text-xs text-muted-foreground hover:bg-accent hover:text-foreground pointer-coarse:py-2.5"
			onclick={() => (whole[p.id] = true)}>{p.list.length - cut(p).length} more</button
		>
	{/if}
{/snippet}

{#snippet lines(list: Issue[])}
	<ul class="divide-y divide-border/60 overflow-hidden rounded-xl border bg-card">
		{#each list as issue (issue.slug)}<li>
				<IssueLine {ws} {issue} {showProject} {words} />
			</li>{/each}
	</ul>
{/snippet}

{#snippet fresh()}
	<Button
		variant="outline"
		size="sm"
		class="h-8 pointer-coarse:h-9"
		needs="notes:write"
		onclick={() => goto(newNoteHref(ws, 'issue', project))}><CircleDotIcon /> New issue</Button
	>
{/snippet}

<div class="@container flex flex-col gap-4" bind:clientWidth={width} {@attach drag.around}>
	<OnIt {ws} {project} />
	{#if issues.length}
		<div class="flex items-center gap-2">
			{#if issues.length > FEW}<SearchBox bind:value={search} hint="Filter the issues" />{/if}
			<span class="ml-auto shrink-0">{@render fresh()}</span>
		</div>
	{/if}
	{#if doing.length}
		<section class="flex flex-col gap-1.5" aria-label="In progress">
			<h3 class="px-1 text-sm font-semibold">
				In progress
				<span class="font-normal text-muted-foreground tabular-nums">{doing.length}</span>
			</h3>
			{@render lines(doing)}
		</section>
	{/if}
	{#if !issues.length}
		<div class="flex flex-col items-center gap-3 py-16 text-center">
			<p class="text-base font-medium">No open issues</p>
			<p class="max-w-sm text-sm text-muted-foreground">
				Sessions file here what they leave open. You can write one yourself, too.
			</p>
			{@render fresh()}
		</div>
	{:else if stacked}
		{#each parts.filter((p) => p.list.length) as p (p.id)}
			<section class="flex flex-col gap-1.5" data-testid="board-{p.id}">
				{@render fold(p)}
				{#if isOpen(p)}
					<div class="flex flex-col gap-2" in:fade={{ duration: motion.fade(120) }}>
						{#each cut(p) as issue (issue.slug)}<IssueCard
								{ws}
								{issue}
								{showProject}
								{words}
							/>{/each}
						{@render more(p)}
					</div>
				{/if}
			</section>
		{/each}
	{:else}
		<div class="grid grid-cols-3 gap-3">
			{#each parts as p (p.id)}
				<section
					class="flex min-w-0 flex-col gap-2 rounded-xl border p-2 transition-colors {over(p.id)
						? 'border-ring bg-accent'
						: 'border-transparent bg-[color-mix(in_oklab,var(--muted)_45%,var(--background))]'}"
					data-drop={p.id}
					data-testid="board-{p.id}"
				>
					<h3 class="px-1 text-sm font-semibold">
						<span class={p.id === 'high' ? 'text-permission' : ''}>{p.title}</span>
						<span class="font-normal text-muted-foreground tabular-nums">{p.list.length}</span>
					</h3>
					{#each cut(p) as issue (issue.slug)}
						<div data-drag={issue.slug} class:opacity-30={drag.now?.key === issue.slug}>
							<IssueCard {ws} {issue} {showProject} {words} />
						</div>
					{/each}
					{@render more(p)}
				</section>
			{/each}
		</div>
	{/if}
	{#if words.length && !doing.length && !rest.length && !done.list.length}
		<p class="px-1 text-sm text-muted-foreground">No issue has these words.</p>
	{/if}
	{#if done.list.length}
		<section class="flex flex-col gap-1.5" data-testid="board-done">
			{@render fold(done)}
			{#if isOpen(done)}
				<div class="flex flex-col gap-1" in:fade={{ duration: motion.fade(120) }}>
					{@render lines(cut(done))}
					{@render more(done)}
				</div>
			{/if}
		</section>
	{/if}
</div>
