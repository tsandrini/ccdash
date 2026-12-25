<script lang="ts">
	// The names offered for a path being typed (`PathComplete`): directories
	// with a slash after them, the picked one kept in view. A tap takes one
	// and leaves the cursor, and a phone's keyboard, where they are.
	import FileIcon from '@lucide/svelte/icons/file';
	import FolderIcon from '@lucide/svelte/icons/folder';
	import type { PathEntry } from '#lib/api/index.js';
	import type { PathComplete } from '#lib/paths.svelte.js';

	let { paths, ontake }: { paths: PathComplete; ontake: (entry: PathEntry) => void } = $props();

	let list = $state<HTMLUListElement | null>(null);

	$effect(() => {
		if (paths.pick >= 0) list?.children[paths.pick]?.scrollIntoView({ block: 'nearest' });
	});
</script>

<div
	class="w-max max-w-[min(28rem,90vw)] min-w-44 overflow-hidden rounded-md border bg-popover text-sm text-popover-foreground shadow-md"
	data-testid="path-menu"
>
	{#if paths.entries.length}
		<ul
			bind:this={list}
			role="listbox"
			aria-label="Names for this path"
			class="max-h-56 overflow-y-auto py-1"
		>
			{#each paths.entries as entry, i (entry.name)}
				<li role="option" aria-selected={i === paths.pick}>
					<button
						type="button"
						tabindex="-1"
						title={entry.name}
						class="flex w-full items-center gap-2 px-2.5 py-1 text-left font-mono text-xs hover:bg-accent pointer-coarse:py-2 {i ===
						paths.pick
							? 'bg-accent text-accent-foreground'
							: ''}"
						onmousedown={(e) => e.preventDefault()}
						onclick={() => ontake(entry)}
					>
						{#if entry.dir}
							<FolderIcon class="size-3.5 shrink-0 text-working" />
						{:else}
							<FileIcon class="size-3.5 shrink-0 text-muted-foreground" />
						{/if}
						<span class="truncate">{entry.name}{entry.dir ? '/' : ''}</span>
					</button>
				</li>
			{/each}
		</ul>
		{#if paths.more}
			<p class="border-t px-2.5 py-1 text-xs text-muted-foreground">There are more: type on</p>
		{/if}
	{:else}
		<p class="px-2.5 py-1.5 text-xs text-muted-foreground" role="status">{paths.note}</p>
	{/if}
</div>
