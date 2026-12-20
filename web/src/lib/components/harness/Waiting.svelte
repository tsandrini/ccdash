<script lang="ts">
	// The drafts that wait for a decision, across every entry: who made
	// each, what it says it changes and how long it has waited, the oldest
	// first. Each opens its entry's drafts, where it is read and decided.
	import type { HarnessEntry, HarnessVersion } from '#lib/api/types.js';
	import { fmtDuration, plural } from '#lib/format.js';
	import { KIND_LABEL, isStale, scopeLabel, whoOf } from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';

	let { entries }: { entries: HarnessEntry[] } = $props();

	type Item = { entry: HarnessEntry; draft: HarnessVersion };
	const waiting = $derived<Item[]>(
		entries
			.flatMap((entry) => entry.drafts.map((draft) => ({ entry, draft })))
			.sort((a, b) => a.draft.created_at - b.draft.created_at)
	);
</script>

{#if waiting.length}
	<section
		class="flex flex-col gap-1 rounded-lg border border-warning/60 bg-warning/5 p-2"
		data-testid="harness-waiting"
	>
		<h2 class="px-1 text-sm font-semibold">
			{plural(waiting.length, 'draft')}
			{waiting.length === 1 ? 'waits' : 'wait'} for a decision
		</h2>
		<ul class="divide-y divide-border/60">
			{#each waiting as { entry, draft } (`${entry.id}/${draft.version}`)}
				<li>
					<a
						href="/harness/{entry.id}?tab=drafts&version={draft.version}"
						class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 rounded px-1 py-1.5 text-sm hover:bg-warning/10"
					>
						<span class="font-mono">{entry.name}</span>
						<span class="text-xs text-muted-foreground"
							>{KIND_LABEL[entry.kind].toLowerCase()} · {scopeLabel(entry.scope)} · version
							{draft.version}</span
						>
						<span class="min-w-0 flex-1 basis-full truncate sm:basis-0"
							>{draft.note || 'no note'}</span
						>
						{#if isStale(draft, entry)}
							<span
								class="rounded bg-warning/30 px-1 text-[11px]"
								title="Another version was published since it was made">behind</span
							>
						{/if}
						{#if entry.removed_at !== null}
							<span class="rounded bg-critical/20 px-1 text-[11px]">entry removed</span>
						{/if}
						<span class="text-xs whitespace-nowrap text-muted-foreground"
							>{whoOf(draft.origin)} · {fmtDuration(Math.max(0, live.now - draft.created_at))} ago</span
						>
					</a>
				</li>
			{/each}
		</ul>
	</section>
{/if}
