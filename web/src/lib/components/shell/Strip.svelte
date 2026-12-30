<script lang="ts">
	// ccdash's own things in a strip over the whole window: what every list
	// shows, the search over everything, the connection, the theme. What is
	// below it is about the page.
	import SearchIcon from '@lucide/svelte/icons/search';
	import ConnState from '#lib/components/app/ConnState.svelte';
	import PrivateChip from '#lib/components/app/PrivateChip.svelte';
	import ThemeToggle from '#lib/components/app/ThemeToggle.svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { palette } from '#lib/palette.svelte.js';
	import PaneButton from './PaneButton.svelte';
	import ScopeSelects from './ScopeSelects.svelte';
</script>

<div
	class="z-30 grid h-10 shrink-0 grid-cols-[minmax(max-content,1fr)_minmax(8rem,26rem)_minmax(max-content,1fr)] items-center gap-3 border-b border-sidebar-border bg-sidebar pr-2 text-sidebar-foreground"
	data-testid="strip"
>
	<div class="flex min-w-0 items-center gap-1">
		<a
			href="/"
			class="flex w-[4.5rem] shrink-0 justify-center"
			title={live.host ? `ccdash on ${live.host}` : 'ccdash'}
			><img src="/icon.svg" alt="ccdash" width="20" height="20" /></a
		>
		<PaneButton />
		<ScopeSelects />
	</div>
	<button
		type="button"
		class="flex h-7 w-full items-center gap-2 rounded-md border border-sidebar-foreground/12 bg-background/60 px-2.5 text-[0.8125rem] text-muted-foreground hover:bg-background"
		aria-label="Search everything (Ctrl k)"
		onclick={() => palette.show()}
		><SearchIcon class="size-3.5" /><span class="truncate">Search everything</span><kbd
			class="ml-auto font-mono text-[10px] opacity-70">ctrl k</kbd
		></button
	>
	<div class="flex items-center justify-end gap-1.5">
		<PrivateChip />
		<ConnState />
		<ThemeToggle size="icon-sm" />
	</div>
</div>
