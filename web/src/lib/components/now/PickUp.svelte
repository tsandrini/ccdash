<script lang="ts">
	// The conversations to go on with: what Claude said last, and what is
	// still open in each, a message begun, work to land, an issue it claims.
	import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import PencilLineIcon from '@lucide/svelte/icons/pencil-line';
	import type { Session } from '#lib/api/types.js';
	import SessionActions from '#lib/components/app/SessionActions.svelte';
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import { plain, shorten } from '#lib/format.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { opening, type Thread } from '#lib/now.js';
	import { sessionMenu } from '#lib/session-menu.js';
	import { label } from '#lib/session.js';
	import { standing, worktreeHref, type Copy } from '#lib/worktrees.js';
	import Item from './Item.svelte';
	import List from './List.svelte';
	import Section from './Section.svelte';

	let { threads, place }: { threads: Thread<Session, Copy>[]; place: (s: Session) => string } =
		$props();

	const FIRST = 5;
	let all = $state(false);
	// NOTE: a line that says one more is as high as that one
	const most = $derived(all || threads.length <= FIRST + 1 ? threads.length : FIRST);
	const chip =
		'relative z-10 inline-flex min-w-0 max-w-full items-center gap-1 text-foreground/80 hover:text-foreground hover:underline pointer-coarse:py-1';
</script>

<Section title="Pick up again" count={threads.length} testid="now-threads">
	<List rest={threads.length - most} more={() => (all = true)}>
		{#each threads.slice(0, most) as t (t.session.id)}
			{@const s = t.session}
			<Item
				title={label(s)}
				href="/sessions/{s.id}"
				where={place(s)}
				since={t.touched}
				line={opening(s.reply?.text)}
				menu={() => sessionMenu(s)}
			>
				{#snippet mark()}<Mark turn="rest" running={!s.asleep} />{/snippet}
				{#snippet chips()}
					{#if t.draft}
						<a href="/sessions/{s.id}" class={chip} title="Begun and not sent">
							<PencilLineIcon class="size-3 shrink-0" aria-hidden="true" />
							<span class="truncate">“{shorten(plain(t.draft), 90)}”</span>
						</a>
					{/if}
					{#each t.trees as w (w.path)}
						<a href={worktreeHref(w)} class={chip} title="Its worktree {w.name}">
							<FolderGitIcon class="size-3 shrink-0" aria-hidden="true" />
							<span class="truncate">{standing(w).text}</span>
						</a>
					{/each}
					{#if t.issue && s.workspace}
						{@const [ws, issue] = [s.workspace, t.issue]}
						<button
							type="button"
							class={chip}
							title="The issue it claims"
							onclick={() => notePanel.show(ws, issue)}
						>
							<CircleDotIcon class="size-3 shrink-0 text-kind-issue" aria-hidden="true" />
							<span class="truncate">issue in progress</span>
						</button>
					{/if}
				{/snippet}
				{#snippet action()}<SessionActions session={s} />{/snippet}
			</Item>
		{/each}
	</List>
</Section>
