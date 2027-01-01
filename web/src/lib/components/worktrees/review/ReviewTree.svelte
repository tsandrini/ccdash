<script lang="ts" generics="T extends TreeFile">
	// The files of a review beside their diffs, as a file manager has them:
	// directories that fold, what became of each file, and over them a field
	// to find one. What is typed, and the kinds picked, hold for the diffs too.
	import CheckIcon from '@lucide/svelte/icons/check';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import FolderIcon from '@lucide/svelte/icons/folder';
	import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square';
	import SearchIcon from '@lucide/svelte/icons/search';
	import XIcon from '@lucide/svelte/icons/x';
	import ResizeHandle from '#lib/components/app/ResizeHandle.svelte';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import type { Menu } from '#lib/menu.js';
	import { treeOf, unfolded, type FileKind } from '#lib/review-tree.js';
	import { cn } from '#lib/utils.js';
	import FileMark from './FileMark.svelte';
	import type { TreeFile } from './tree-file.js';

	let {
		files,
		current,
		kinds,
		query = $bindable(),
		kind = $bindable(),
		folds = $bindable(),
		menuOf,
		ongo
	}: {
		/** Those that are listed. */
		files: T[];
		/** The one in view. */
		current: string | null;
		/** How many there are of each kind, whatever is picked. */
		kinds: Record<FileKind, number>;
		query: string;
		/** The one kind that is listed; null is all of them. */
		kind: FileKind | null;
		folds: Record<string, boolean>;
		menuOf: (file: T) => () => Menu;
		ongo: (file: T) => void;
	} = $props();

	const KINDS: [FileKind, string][] = [
		['new', 'new'],
		['changed', 'changed'],
		['deleted', 'deleted']
	];
	const many = $derived(KINDS.filter(([k]) => kinds[k]).length > 1);
	const rows = $derived(treeOf(files));
	// NOTE: what was looked for shows, folded away or not
	const shown = $derived(query.trim() ? rows : unfolded(rows, (path) => folds[path] ?? false));

	let list = $state<HTMLElement | null>(null);
	$effect(() => {
		if (!current) return;
		list
			?.querySelector(`[data-leaf="${CSS.escape(current)}"]`)
			?.scrollIntoView({ block: 'nearest' });
	});
	const inset = (depth: number) => `${0.5 + depth * 0.75}rem`;
</script>

<nav
	class="relative flex w-64 shrink-0 flex-col border-r text-[0.8125rem]"
	aria-label="Files"
	data-testid="review-files"
>
	<div class="flex flex-col gap-1.5 border-b p-1.5">
		<div class="relative">
			<SearchIcon
				class="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
			/>
			<input
				type="search"
				class="h-7 w-full rounded-md border bg-transparent pr-7 pl-7 text-xs outline-none placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/40 [&::-webkit-search-cancel-button]:hidden"
				placeholder="Filter files"
				aria-label="Filter files"
				title="Filter files (/)"
				data-testid="review-filter"
				bind:value={query}
				onkeydown={(e) => {
					if (e.key === 'Enter') {
						const first = rows.find((r) => !r.dir);
						if (first && !first.dir) ongo(first.item);
					}
				}}
			/>
			{#if query}<button
					type="button"
					class="absolute top-1/2 right-1 -translate-y-1/2 rounded p-1 text-muted-foreground hover:text-foreground"
					aria-label="Empty the filter"
					onclick={() => (query = '')}><XIcon class="size-3" /></button
				>{/if}
		</div>
		{#if many}
			<div class="flex gap-1" role="group" aria-label="Which kind">
				{#each KINDS as [k, name] (k)}
					{#if kinds[k]}<button
							type="button"
							class={cn(
								'flex min-w-0 flex-1 items-center justify-center gap-1 rounded-md border border-transparent px-1 py-0.5 text-xs text-muted-foreground tabular-nums hover:bg-foreground/[0.05]',
								kind === k && 'border-border bg-foreground/[0.08] text-foreground'
							)}
							aria-pressed={kind === k}
							title={kind === k ? 'All kinds again' : `Only the ${name} files`}
							data-testid="review-kind-{k}"
							onclick={() => (kind = kind === k ? null : k)}
							><FileMark kind={k} class="size-3" />
							{kinds[k]}<span class="sr-only">{name}</span></button
						>{/if}
				{/each}
			</div>
		{/if}
	</div>
	<div bind:this={list} class="min-h-0 flex-1 overflow-y-auto py-1">
		{#each shown as r (r.dir ? `${r.path}/` : r.path)}
			{#if r.dir}
				{@const folded = !query.trim() && folds[r.path]}
				{@const done = r.items.every((f) => f.is === 'seen')}
				<button
					type="button"
					class={cn(
						'flex w-full min-w-0 items-center gap-1 py-[3px] pr-2 text-left text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground',
						folded && current?.startsWith(`${r.path}/`) && 'bg-foreground/[0.08]'
					)}
					style:padding-left={inset(r.depth)}
					aria-expanded={!folded}
					title={r.path}
					data-dir={r.path}
					onclick={() => (folds[r.path] = !folded)}
				>
					<ChevronRightIcon
						class={cn('size-3 shrink-0 transition-transform', !folded && 'rotate-90')}
					/>
					{#if folded}<FolderIcon class="size-3.5 shrink-0" />{:else}<FolderOpenIcon
							class="size-3.5 shrink-0"
						/>{/if}
					<span class="min-w-0 truncate">{r.name}</span>
					{#if folded}<span class="ml-auto shrink-0 pl-1 text-xs tabular-nums"
							>{r.items.length}</span
						>{/if}
					{#if done}<CheckIcon
							class={cn('size-3 shrink-0 text-your-turn', !folded && 'ml-auto')}
							aria-label="All seen"
						/>{/if}
				</button>
			{:else}
				{@const f = r.item}
				<button
					type="button"
					class={cn(
						'flex w-full min-w-0 items-center gap-1.5 py-[3px] pr-2 text-left hover:bg-foreground/[0.05]',
						current === f.path && 'bg-foreground/[0.08]'
					)}
					style:padding-left="calc({inset(r.depth)} + 1rem)"
					aria-current={current === f.path || undefined}
					title={f.path}
					data-leaf={f.path}
					{@attach contextMenu(menuOf(f))}
					onclick={() => ongo(f)}
				>
					<FileMark kind={f.kind} />
					<span
						class={cn(
							'min-w-0 flex-1 truncate',
							f.kind === 'new' && 'text-your-turn',
							f.kind === 'deleted' && 'text-critical line-through decoration-critical/60',
							f.is === 'seen' && 'opacity-55'
						)}>{r.name}</span
					>
					{#if f.said}<span
							class="flex shrink-0 items-center gap-0.5 text-xs text-muted-foreground tabular-nums"
							><MessageSquareIcon class="size-3" aria-label="Remarks" />{f.said}</span
						>{/if}
					{#if f.is === 'seen'}<CheckIcon
							class="size-3.5 shrink-0 text-your-turn"
							aria-label="Seen"
						/>
					{:else if f.is === 'changed'}<i
							class="mx-1 size-1.5 shrink-0 rounded-full bg-working"
							role="img"
							aria-label="Changed since you saw it"
							title="Changed since you saw it"
						></i>{/if}
				</button>
			{/if}
		{:else}
			<p class="px-3 py-2 text-xs text-muted-foreground">No file has that.</p>
		{/each}
	</div>
	<ResizeHandle name="review-files" label="The files" edge="right" min={10} max={36} keep={24} />
</nav>
