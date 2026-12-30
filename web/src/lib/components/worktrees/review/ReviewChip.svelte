<script lang="ts">
	// Your remarks in the message field, as a thing that goes along like a
	// picture does: how many, whether some may be settled by now, what
	// Claude will read, and holding them back.
	import { untrack } from 'svelte';
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import XIcon from '@lucide/svelte/icons/x';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import CopyButton from '#lib/components/app/CopyButton.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Popover from '#lib/components/ui/popover/index.js';
	import { plain, plural } from '#lib/format.js';
	import { inOrder, standingOf } from '#lib/review-message.js';
	import type { Review } from '#lib/review.svelte.js';
	import type { Remark } from '#lib/review.js';

	let {
		review,
		name,
		stamp,
		onopen
	}: {
		review: Review;
		/** What its worktree is called. */
		name: string;
		/** Changes when the worktree does: the remarks are measured again. */
		stamp: string;
		/** Shows the review, at a file of it. */
		onopen: (at?: { path: string; line: number | null }) => void;
	} = $props();

	$effect(() => {
		void stamp;
		untrack(() => void review.read());
	});
	const remarks = $derived(inOrder(review.open));
	const n = $derived(remarks.length);
	const settled = $derived(review.settled);
	let raw = $state(false);
	let open = $state(false);
	const where = (r: Remark) => {
		const { line } = standingOf(r, review.now);
		const last = line === null ? null : line + r.code.split('\n').length - 1;
		return `${r.path.split('/').pop()}${line === null ? '' : `:${line}${last === line ? '' : `–${last}`}`}`;
	};
</script>

<div
	class="soft-in inline-flex max-w-full items-center rounded-md border text-xs {review.goes
		? 'border-working/40 bg-working/[0.08]'
		: 'border-dashed'}"
	data-testid="review-chip"
	data-goes={review.goes}
>
	<Popover.Root bind:open>
		<Popover.Trigger>
			{#snippet child({ props })}
				<button
					{...props}
					type="button"
					class="flex min-w-0 items-center gap-1.5 rounded-l-md py-1.5 pr-1.5 pl-2 hover:bg-foreground/[0.05]"
					title="What goes to Claude"
				>
					<FolderGitIcon class="size-3.5 shrink-0 text-working" />
					<span class="truncate font-medium">{plural(n, 'remark')} on {name}</span>
					{#if settled}<span class="shrink-0 text-warning"
							>{settled === n && n > 1 ? 'all' : settled} may be settled</span
						>{/if}
					{#if !review.goes}<span class="shrink-0 text-muted-foreground">held back</span>{/if}
				</button>
			{/snippet}
		</Popover.Trigger>
		<Popover.Content
			side="top"
			align="start"
			class="flex w-[30rem] max-w-[94vw] flex-col gap-0 p-0"
		>
			<div class="flex items-center gap-1 border-b py-1.5 pr-1.5 pl-3 text-xs">
				<span class="font-medium">{raw ? 'What Claude reads' : 'Your remarks'}</span>
				<span class="ml-auto"></span>
				{#if raw}<CopyButton text={() => review.message(name)} what="Copy it" />{/if}
				<Button variant="ghost" size="xs" onclick={() => (raw = !raw)}
					>{raw ? 'As a list' : 'What Claude reads'}</Button
				>
				<Button
					variant="ghost"
					size="xs"
					onclick={() => {
						open = false;
						onopen();
					}}>Open the review</Button
				>
			</div>
			{#if raw}
				<pre
					class="max-h-80 overflow-auto px-3 py-2 font-mono text-[0.7rem] leading-relaxed break-words whitespace-pre-wrap"
					data-testid="review-raw">{review.message(name)}</pre>
			{:else}
				<ul class="flex max-h-80 flex-col overflow-auto py-1">
					{#each remarks as r (r.id)}
						{@const is = standingOf(r, review.now).is}
						<li class="group/one flex items-start hover:bg-foreground/[0.04]">
							<button
								type="button"
								class="flex min-w-0 flex-1 flex-col px-3 py-1.5 text-left"
								onclick={() => {
									open = false;
									onopen({ path: r.path, line: r.line });
								}}
							>
								<span class="flex max-w-full gap-2 text-xs text-muted-foreground">
									<span class="truncate font-mono">{where(r)}</span>
									{#if is === 'gone'}<span class="shrink-0 text-warning"
											>the lines changed since</span
										>
									{:else if is === 'changed'}<span class="shrink-0">the file changed since</span
										>{/if}
								</span>
								<span class="line-clamp-2 text-sm">{plain(r.text)}</span>
							</button>
							<Button
								variant="ghost"
								size="icon-xs"
								class="mt-1.5 mr-1.5 shrink-0"
								aria-label="Take this remark back"
								title="Take this remark back"
								onclick={() => review.drop(r.id)}><XIcon /></Button
							>
						</li>
					{/each}
				</ul>
			{/if}
		</Popover.Content>
	</Popover.Root>
	{#if review.goes}
		<Button
			variant="ghost"
			size="icon-xs"
			class="mr-0.5"
			aria-label="Hold them back"
			title="Hold them back: they stay in the review"
			onclick={() => (review.goes = false)}><XIcon /></Button
		>
	{:else}
		<Button
			variant="ghost"
			size="xs"
			class="mr-0.5"
			title="They go with this message"
			onclick={() => (review.goes = true)}><PlusIcon /> Attach</Button
		>
	{/if}
</div>
