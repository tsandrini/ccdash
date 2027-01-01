<script lang="ts">
	// What works right now, a row each: what it does this moment, how far its
	// list of tasks is, what runs under it.
	import type { Session } from '#lib/api/types.js';
	import Meter from '#lib/components/app/Meter.svelte';
	import SessionActions from '#lib/components/app/SessionActions.svelte';
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import { fmtDuration, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { sessionMenu } from '#lib/session-menu.js';
	import { quietFor } from '#lib/session.js';
	import type { SideRow } from '#lib/side-list.js';
	import Item from './Item.svelte';
	import List from './List.svelte';
	import Section from './Section.svelte';

	let {
		rows,
		place
	}: { rows: { row: SideRow; session: Session }[]; place: (s: Session) => string } = $props();
</script>

<Section title="At work" count={rows.length} testid="now-works">
	<List>
		{#each rows as { row, session: s } (s.id)}
			{@const quiet = quietFor(s, live.now)}
			{@const done = s.tasks.filter((t) => t.status === 'completed').length}
			{@const task = s.tasks.find((t) => t.status === 'in_progress')}
			{@const going = row.kids.filter((k) => k.turn !== 'rest')}
			<Item
				title={row.title}
				href={row.href}
				where={place(s)}
				since={s.turn?.started_at ?? s.activity_since}
				line={row.line}
				menu={() => sessionMenu(s)}
			>
				{#snippet mark()}<Mark turn="working" running />{/snippet}
				{#snippet chips()}
					{#if s.tasks.length}
						<span class="flex min-w-0 items-center gap-1.5">
							<Meter pct={(100 * done) / s.tasks.length} level="normal" label="tasks" />
							<span class="shrink-0 tabular-nums">{done}/{s.tasks.length}</span>
							{#if task}<span class="min-w-0 truncate text-muted-foreground"
									>{task.active_form || task.subject}</span
								>{/if}
						</span>
					{/if}
					{#if going.length}
						<span class="text-muted-foreground" title={going.map((k) => k.title).join('\n')}
							>{plural(going.length, 'agent')} under it</span
						>
					{/if}
					{#if quiet !== null}
						<span class="font-medium" title="Nothing was heard of it for this long"
							>⚠︎ quiet for {fmtDuration(quiet).split(' ')[0]}</span
						>
					{/if}
				{/snippet}
				{#snippet action()}<SessionActions session={s} />{/snippet}
			</Item>
		{/each}
	</List>
</Section>
