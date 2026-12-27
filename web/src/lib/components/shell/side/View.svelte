<script lang="ts">
	// The foot of the session list: how it is laid out, and whether a
	// running session says what it does.
	import type { Component } from 'svelte';
	import BellDotIcon from '@lucide/svelte/icons/bell-dot';
	import Clock3Icon from '@lucide/svelte/icons/clock-3';
	import FolderIcon from '@lucide/svelte/icons/folder';
	import Rows2Icon from '@lucide/svelte/icons/rows-2';
	import { LAYOUTS, side, type Layout } from '#lib/side.svelte.js';
	import { cn } from '#lib/utils.js';

	const SAYS: Record<Layout, { label: string; title: string; icon: Component }> = {
		projects: { label: 'Projects', title: 'By project', icon: FolderIcon },
		recent: { label: 'Recent', title: 'By when you last wrote', icon: Clock3Icon },
		attention: { label: 'Attention', title: 'What needs you first', icon: BellDotIcon }
	};
	const PRESSED = 'bg-background text-foreground shadow-sm';
</script>

<div
	class="flex shrink-0 items-center gap-1.5 border-t border-sidebar-border px-2 py-1.5"
	data-testid="side-view"
>
	<div
		class="flex min-w-0 flex-1 rounded-md bg-sidebar-foreground/6 p-0.5"
		role="group"
		aria-label="How the sessions are listed"
	>
		{#each LAYOUTS as layout (layout)}
			{@const { label, title, icon: Icon } = SAYS[layout]}
			<button
				type="button"
				class={cn(
					'flex h-6 min-w-0 flex-1 items-center justify-center rounded-[5px] px-1 text-xs text-muted-foreground hover:text-sidebar-foreground pointer-coarse:h-8',
					side.layout === layout && PRESSED
				)}
				aria-pressed={side.layout === layout}
				aria-label={label}
				{title}
				onclick={() => side.set({ layout })}
			>
				<Icon class="size-3.5 @min-[14rem]/pane:hidden" />
				<span class="hidden @min-[14rem]/pane:inline">{label}</span>
			</button>
		{/each}
	</div>
	<button
		type="button"
		class={cn(
			'flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground pointer-coarse:size-9',
			side.lines === 2 && 'bg-sidebar-foreground/8 text-sidebar-foreground'
		)}
		aria-pressed={side.lines === 2}
		aria-label="Show what running sessions do"
		title="What running sessions do, on a second line"
		onclick={() => side.set({ lines: side.lines === 2 ? 1 : 2 })}
	>
		<Rows2Icon class="size-4" />
	</button>
</div>
