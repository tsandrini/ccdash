<script lang="ts">
	// What was written down last: progress of the sessions and their reports.
	import ChartColumnIcon from '@lucide/svelte/icons/chart-column';
	import { fetchProgress, fetchReports } from '#lib/api/index.js';
	import { bare } from '#lib/now.js';
	import { live } from '#lib/live/store.svelte.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { openHref } from '#lib/notes.js';
	import { Paged } from '#lib/paged.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { ago } from '#lib/side-list.js';
	import Section from './Section.svelte';

	const MOST = 6;
	const WEEK_MS = 7 * 24 * 3_600_000;
	const read = () => ({ workspace: scope.params().workspace, limit: MOST });

	const progress = new Paged({
		read,
		fetch: fetchProgress,
		key: (e) => `${e.workspace}/${e.slug}`,
		needs: 'notes:read',
		notes: true
	});
	const reports = new Paged({
		read,
		fetch: fetchReports,
		key: (r) => `${r.workspace}/${r.slug}`,
		needs: 'notes:read',
		notes: true
	});
	const items = $derived(
		[
			...progress.items.map((e) => ({ at: e.logged_at, card: e })),
			...reports.items
				.filter((r) => live.now - r.made_at < WEEK_MS)
				.map((r) => ({ at: r.made_at, card: r }))
		]
			.sort((a, b) => b.at - a.at)
			.slice(0, MOST)
	);
</script>

{#if items.length}
	<Section title="Lately" testid="now-lately">
		<ol class="ml-2 flex flex-col border-l">
			{#each items as { at, card } (`${card.workspace}/${card.slug}`)}
				<li class="relative flex min-w-0 flex-col gap-0.5 pb-3 pl-4 text-sm last:pb-0">
					<span
						class="absolute top-1.5 -left-[4.5px] size-2 rounded-full {card.kind === 'report'
							? 'bg-kind-report'
							: 'bg-kind-progress'}"
						aria-hidden="true"
					></span>
					{#if card.kind === 'report'}
						<a href={openHref(card)} class="line-clamp-2 hover:underline">{bare(card.title)}</a>
					{:else}
						<button
							type="button"
							class="line-clamp-2 text-left hover:underline"
							onclick={() => notePanel.show(card.workspace, card.slug)}>{bare(card.title)}</button
						>
					{/if}
					<span class="flex min-w-0 items-center gap-1 text-xs text-muted-foreground">
						{#if card.kind === 'report'}<ChartColumnIcon class="size-3" aria-hidden="true" /> Report ·{/if}
						<span class="truncate"
							>{card.project ?? live.wsName(card.workspace)} · {ago(live.now - at)}</span
						>
					</span>
				</li>
			{/each}
		</ol>
	</Section>
{/if}
