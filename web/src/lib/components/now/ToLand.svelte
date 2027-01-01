<script lang="ts">
	// Worktrees that hold work nobody is at any more: to read through, and
	// the commands that land them, which are the owner's to run.
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import CopyButton from '#lib/components/app/CopyButton.svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { label } from '#lib/session.js';
	import { landing, standing, worktreeHref, type Task } from '#lib/worktrees.js';
	import Item from './Item.svelte';
	import List from './List.svelte';
	import Section from './Section.svelte';

	let { tasks, total }: { tasks: Task[]; total: number } = $props();

	const from = (t: Task) => {
		const s = t.sessions.map((id) => live.sessions.get(id)).find((s) => s !== undefined);
		return s ? label(s) : null;
	};
	const line = (t: Task) =>
		[
			standing(t.lead).text,
			t.lead.behind ? `${t.lead.behind} behind` : null,
			t.conflicts ? `${t.conflicts} in conflict` : null,
			from(t)
		]
			.filter(Boolean)
			.join(' · ');
</script>

<Section
	title="To land"
	count={total}
	href="/worktrees?state=work"
	all="Worktrees"
	testid="now-trees"
>
	<List>
		{#each tasks as t (t.key)}
			{@const commands = landing(t.lead)}
			<Item
				title={t.name}
				href={worktreeHref(t.lead)}
				where={t.project ?? live.wsName(t.workspace)}
				since={t.changedAt}
				line={line(t)}
			>
				{#snippet mark()}<FolderGitIcon
						class="size-4 text-muted-foreground"
						aria-hidden="true"
					/>{/snippet}
				{#snippet action()}
					{#if commands.length}<CopyButton
							text={() => commands.join('\n')}
							what="Copy the commands that land it"
							class="pointer-coarse:size-8"
						/>{/if}
				{/snippet}
			</Item>
		{/each}
	</List>
</Section>
