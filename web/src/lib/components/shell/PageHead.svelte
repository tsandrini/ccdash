<script lang="ts">
	// A page's name in the bar: the way down to it, what there is to say of
	// it in a few figures, and behind the "i" what the page is; and what
	// "Actions" offers there.
	import type { Snippet } from 'svelte';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import InfoIcon from '@lucide/svelte/icons/info';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Popover from '#lib/components/ui/popover/index.js';
	import { layout } from '#lib/layout.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import InBar from './InBar.svelte';
	import ScopeChip from './ScopeChip.svelte';
	import type { MenuItem } from '#lib/menu.js';
	import { pageMenu } from '#lib/page-menu.js';
	import { cn } from '#lib/utils.js';
	import { topbar } from '#lib/topbar.svelte.js';
	import { page } from '$app/state';

	let {
		title,
		crumbs = [],
		figure,
		about,
		mark,
		actions,
		scoped = true
	}: {
		title: string;
		/** The pages it is under, the outermost first. */
		crumbs?: { label: string; href: string }[];
		figure?: string | Snippet;
		about?: string | Snippet;
		/** After the name: a lock, a badge. */
		mark?: Snippet;
		/** What can be done with what it shows, asked when "Actions" opens. */
		actions?: () => MenuItem[][];
		/** What the shell is narrowed to changes what is on it; `ws`: the
		 * workspaces do, the machines do not. */
		scoped?: boolean | 'ws';
	} = $props();
	/** What the page is, unless that is the line beside its name already. */
	const more = $derived(about === figure ? undefined : about);

	$effect.pre(() =>
		topbar.offer(() => pageMenu(title, actions?.() ?? [], page.url.pathname + page.url.search))
	);
</script>

{#snippet say(what: string | Snippet)}
	{#if typeof what === 'string'}{what}{:else}{@render what()}{/if}
{/snippet}

{#if shell.phone}
	{#if figure || about || crumbs.length}
		<div class="flex flex-col gap-1 text-xs text-muted-foreground">
			{#if crumbs.length}
				<div class="flex flex-wrap items-center gap-1 text-sm">
					{#each crumbs as c (c.href)}
						<a class="hover:underline" href={c.href}>{c.label}</a>
						<ChevronRightIcon class="size-3.5 opacity-60" aria-hidden="true" />
					{/each}
					<h1 class="text-base font-semibold text-foreground">{title}</h1>
					{@render mark?.()}
				</div>
			{/if}
			{#if figure}<p class="text-sm">{@render say(figure)}</p>{/if}
			{#if more}<p>{@render say(more)}</p>{/if}
		</div>
	{/if}
{:else}
	<InBar place="head">
		<div class="flex min-w-0 items-center gap-1.5">
			{#each crumbs as c (c.href)}
				<a
					class="shrink-0 rounded px-0.5 text-sm text-muted-foreground hover:text-foreground hover:underline"
					href={c.href}>{c.label}</a
				>
				<ChevronRightIcon class="size-3.5 shrink-0 text-muted-foreground/60" aria-hidden="true" />
			{/each}
			<h1 class="min-w-0 truncate text-sm font-semibold">{title}</h1>
			{@render mark?.()}
			{#if scoped && layout.now.scope === 'side'}<ScopeChip
					only={scoped === 'ws' ? 'ws' : undefined}
				/>{/if}
			{#if figure}
				<span
					class="hidden min-w-0 shrink truncate pl-1 text-xs text-muted-foreground tabular-nums @3xl/bar:inline"
					title={typeof figure === 'string' ? figure : undefined}
					data-testid="bar-figure">{@render say(figure)}</span
				>
			{/if}
			{#if about || figure}
				<!-- NOTE: a figure alone is behind it only where the bar has no room for it -->
				<Popover.Root>
					<Popover.Trigger>
						{#snippet child({ props })}
							<Button
								{...props}
								variant="ghost"
								size="icon-xs"
								class={cn('shrink-0 text-muted-foreground', !about && '@3xl/bar:hidden')}
								aria-label="What this page is"
								title="What this page is"><InfoIcon /></Button
							>
						{/snippet}
					</Popover.Trigger>
					<Popover.Content align="start" class="w-96 text-sm leading-relaxed text-muted-foreground"
						>{#if figure}<p class="text-foreground">
								{@render say(figure)}
							</p>{/if}{#if more}<p data-testid="page-about">
								{@render say(more)}
							</p>{/if}</Popover.Content
					>
				</Popover.Root>
			{/if}
		</div>
	</InBar>
{/if}
