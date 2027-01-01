<script lang="ts">
	// Issues worth starting, the pressing ones first and the last ones told
	// of before older ones: a session on one is a click away. One that a
	// session has claimed is not here.
	import ChevronUpIcon from '@lucide/svelte/icons/chevron-up';
	import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
	import PlayIcon from '@lucide/svelte/icons/play';
	import type { Hit } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { bare, opening } from '#lib/now.js';
	import { issueMenu, noHost, workOn } from '#lib/issue-menu.js';
	import { live } from '#lib/live/store.svelte.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { line } from '#lib/notes.js';
	import Item from './Item.svelte';
	import List from './List.svelte';
	import Section from './Section.svelte';

	let { issues, high }: { issues: Hit[]; high: number } = $props();

	const menu = (i: Hit) =>
		issueMenu(i.workspace, {
			...i,
			in_progress: false,
			working: null,
			last_progress: null,
			closed_at: null
		});
</script>

<Section
	title="Next up"
	note={high ? `${high} of high priority` : undefined}
	href="/projects"
	all="Projects"
	testid="now-issues"
>
	<List>
		{#each issues as i (`${i.workspace}/${i.slug}`)}
			<Item
				title={bare(i.title)}
				open={() => notePanel.show(i.workspace, i.slug)}
				where={i.project ?? live.wsName(i.workspace)}
				since={i.updated_at}
				line={opening(line(i)).replaceAll(/\[\[|\]\]/g, '')}
				menu={() => menu(i)}
			>
				{#snippet mark()}
					{#if i.priority === 'high'}<ChevronUpIcon
							class="size-4 text-kind-issue"
							aria-label="High priority"
						/>{:else}<CircleDotIcon class="size-4 text-muted-foreground" aria-hidden="true" />{/if}
				{/snippet}
				{#snippet action()}
					<Button
						variant="ghost"
						size="icon-xs"
						class="pointer-coarse:size-8"
						needs="sessions:launch"
						disabled={Boolean(noHost())}
						aria-label="Start a session on {i.title}"
						title={noHost() ?? 'Start a session on it'}
						onclick={() => workOn(i.workspace, i)}><PlayIcon /></Button
					>
				{/snippet}
			</Item>
		{/each}
	</List>
</Section>
