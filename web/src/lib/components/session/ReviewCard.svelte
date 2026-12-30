<script lang="ts">
	// A review in the chat, as it went to Claude: its remarks by file, each
	// with the lines it is about behind it. A place opens the review there.
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import { parse } from '#lib/attachments.svelte.js';
	import { plural } from '#lib/format.js';
	import type { SentRemark, SentReview } from '#lib/review-message.js';
	import Attachments from './Attachments.svelte';
	import PlainText from './PlainText.svelte';

	let {
		review: r,
		onopen
	}: {
		review: SentReview;
		onopen?: (at?: { path: string; line: number | null }) => void;
	} = $props();

	/** Remarks shown before you ask for the rest. */
	const FIRST = 6;
	let all = $state(false);
	let quotes = $state<Record<number, boolean>>({});
	const shown = $derived(all ? r.remarks : r.remarks.slice(0, FIRST));
	const files = $derived(new Set(r.remarks.map((x) => x.file)).size);
	const lines = ({ lines: l }: SentRemark) =>
		!l ? 'whole file' : l[0] === l[1] ? `line ${l[0]}` : `lines ${l[0]}–${l[1]}`;
</script>

<div
	class="w-full max-w-[90%] overflow-hidden rounded-lg border bg-card text-sm"
	data-testid="review-card"
>
	<button
		type="button"
		class="flex w-full items-center gap-2 border-b bg-muted/40 px-3 py-1.5 text-left text-xs enabled:hover:bg-muted"
		disabled={!onopen}
		title={onopen ? `Open the review of ${r.path}` : r.path}
		onclick={() => onopen?.()}
	>
		<FolderGitIcon class="size-3.5 shrink-0 text-muted-foreground" />
		<span class="truncate font-medium">Review of {r.name}</span>
		<span class="ml-auto shrink-0 text-muted-foreground"
			>{plural(r.remarks.length, 'remark')}{files > 1 ? ` in ${files} files` : ''}</span
		>
	</button>
	<ol class="flex flex-col py-1">
		{#each shown as x, i (x.n)}
			{@const said = parse(x.text)}
			{#if x.file !== shown[i - 1]?.file}
				<li class="truncate px-3 pt-1.5 font-mono text-xs text-muted-foreground" title={x.file}>
					{x.file}
				</li>
			{/if}
			<li class="flex gap-2 px-3 py-1">
				<span class="w-4 shrink-0 text-right text-xs leading-5 text-muted-foreground tabular-nums"
					>{x.n}</span
				>
				<div class="flex min-w-0 flex-1 flex-col gap-1">
					{#if said.text}<p class="break-words whitespace-pre-wrap">
							<PlainText text={said.text} />
						</p>{/if}
					{#if said.ids.length}<Attachments
							ids={said.ids}
							failed={said.failed}
							made={said.made}
						/>{/if}
					{#if quotes[x.n]}<pre
							class="soft-in overflow-x-auto border-l-2 pl-2 font-mono text-xs text-muted-foreground">{x.code}</pre>{/if}
					<p class="flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
						<button
							type="button"
							class="enabled:hover:text-foreground enabled:hover:underline"
							disabled={!x.code}
							aria-expanded={Boolean(quotes[x.n])}
							title={x.code ? 'The lines it is about' : undefined}
							onclick={() => (quotes[x.n] = !quotes[x.n])}>{lines(x)}</button
						>
						{#if x.note}<span>{x.note.replace(/^as of [0-9a-f]+, /, 'written ')}</span>{/if}
						{#if onopen}<button
								type="button"
								class="hover:text-foreground hover:underline"
								onclick={() => onopen({ path: x.file, line: x.lines?.[0] ?? null })}>show it</button
							>{/if}
					</p>
				</div>
			</li>
		{/each}
	</ol>
	{#if r.remarks.length > FIRST}
		<button
			type="button"
			class="w-full border-t px-3 py-1 text-left text-xs text-muted-foreground hover:text-foreground"
			onclick={() => (all = !all)}>{all ? 'Fewer' : `${r.remarks.length - FIRST} more`}</button
		>
	{/if}
</div>
