<script lang="ts">
	// A row of the Now page: a mark, a name with where it belongs and how
	// old it is, a line on it with what is open, and what to do about it. The
	// whole row leads on; the buttons in it stand above that.
	import type { Snippet } from 'svelte';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { Menu } from '#lib/menu.js';
	import { ago } from '#lib/side-list.js';

	let {
		title,
		href,
		open,
		where,
		since,
		line,
		mark,
		chips,
		action,
		menu
	}: {
		title: string;
		/** Where the row leads; or `open`, what it opens beside the page. */
		href?: string;
		open?: () => void;
		where?: string;
		since?: number;
		line?: string;
		mark: Snippet;
		/** What is left open, as chips. */
		chips?: Snippet;
		action?: Snippet;
		menu?: () => Menu | null;
	} = $props();
	const hit =
		'text-left font-medium outline-none after:absolute after:inset-0 focus-visible:after:rounded-lg focus-visible:after:ring-2 focus-visible:after:ring-ring/60 focus-visible:after:ring-inset';
</script>

<li
	class="relative flex min-w-0 items-start gap-2.5 px-3 py-2.5 transition-colors hover:bg-accent/50 data-menu-open:bg-accent/70"
	{@attach contextMenu(() => menu?.() ?? null)}
>
	<span class="flex h-5 shrink-0 items-center">{@render mark()}</span>
	<div class="flex min-w-0 flex-1 flex-col gap-0.5 text-sm">
		<div class="flex min-w-0 items-baseline gap-2">
			{#if href}<a {href} class="{hit} min-w-0 truncate" {title}>{title}</a>
			{:else}<button type="button" onclick={open} class="{hit} min-w-0 truncate" {title}
					>{title}</button
				>{/if}
			{#if since}<span class="ml-auto shrink-0 text-xs text-muted-foreground tabular-nums"
					>{ago(live.now - since)}</span
				>{/if}
		</div>
		{#if where || line}<p class="flex min-w-0 items-baseline gap-1.5 text-xs text-muted-foreground">
				{#if where}<span class="max-w-[45%] shrink-0 truncate font-medium text-foreground/70"
						>{where}</span
					>{/if}
				{#if line}<span class="min-w-0 truncate">{line}</span>{/if}
			</p>{/if}
		{#if chips}<div
				class="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 text-xs empty:hidden"
			>
				{@render chips()}
			</div>{/if}
	</div>
	{#if action}<div class="relative z-10 flex shrink-0 items-center gap-1 self-center">
			{@render action()}
		</div>{/if}
</li>
