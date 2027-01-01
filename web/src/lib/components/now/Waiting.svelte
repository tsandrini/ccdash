<script lang="ts" module>
	/** Something outside a session that wants a decision, as a row. */
	export type Want = { key: string; title: string; line: string; href: string };
</script>

<script lang="ts">
	// What waits for the owner, the sessions first: each with its answer in
	// place. Then what sessions propose, and what the rest of the system asks.
	import CircleHelpIcon from '@lucide/svelte/icons/circle-help';
	import type { Session } from '#lib/api/types.js';
	import ProposalCard from '#lib/components/harness/ProposalCard.svelte';
	import type { Waiting } from '#lib/proposals.js';
	import Item from './Item.svelte';
	import List from './List.svelte';
	import Section from './Section.svelte';
	import WaitingCard from './WaitingCard.svelte';

	let {
		sessions,
		proposed,
		wants,
		place
	}: {
		sessions: Session[];
		proposed: Waiting[];
		wants: Want[];
		place: (s: Session) => string;
	} = $props();

	/** More proposals than these stand here as a line each. */
	const UNFOLDED = 1;
	const cols =
		'grid gap-3 grid-cols-[repeat(auto-fill,minmax(min(100%,26rem),1fr))] has-[>:only-child]:grid-cols-1';
</script>

<Section
	title="Waiting for you"
	count={sessions.length + proposed.length + wants.length}
	testid="now-waits"
>
	{#if sessions.length || proposed.length}
		<div class={cols}>
			{#each sessions as s (s.id)}<WaitingCard session={s} place={place(s)} />{/each}
			{#each proposed as waiting (`${waiting.entry.id}/${waiting.draft.version}`)}
				<ProposalCard {waiting} from fold={proposed.length > UNFOLDED} />
			{/each}
		</div>
	{/if}
	{#if wants.length}
		<List>
			{#each wants as w (w.key)}
				<Item title={w.title} line={w.line} href={w.href}>
					{#snippet mark()}<CircleHelpIcon
							class="size-4 text-warning"
							aria-hidden="true"
						/>{/snippet}
				</Item>
			{/each}
		</List>
	{/if}
</Section>
