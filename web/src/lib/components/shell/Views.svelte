<script lang="ts" module>
	export type View = {
		id: string;
		label: string;
		/** A count behind the name. */
		n?: number;
		/** What of it waits for you. */
		wants?: number;
		wantsTitle?: string;
		icon?: Component;
		/** It is a page of its own. */
		href?: string;
	};
</script>

<script lang="ts">
	// A page's views as a row of names, one of them open. Many of them become
	// a line of their own, and a menu where the bar is too narrow for that.
	import type { Component } from 'svelte';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { shell } from '#lib/shell.svelte.js';
	import { cn } from '#lib/utils.js';
	import { goto } from '$app/navigation';

	let {
		views,
		now,
		onpick,
		label,
		many = false
	}: {
		views: readonly View[];
		now: string;
		onpick?: (id: string) => void;
		label: string;
		/** So many that they have a line of their own in the bar. */
		many?: boolean;
	} = $props();

	const open = $derived(views.find((v) => v.id === now));

	/** The arrows go to the view beside it, Home and End to the first and the last. */
	function onkey(e: KeyboardEvent & { currentTarget: HTMLElement }) {
		const at = views.findIndex((v) => v.id === now);
		const last = views.length - 1;
		const to = {
			ArrowLeft: at ? at - 1 : last,
			ArrowRight: at < last ? at + 1 : 0,
			Home: 0,
			End: last
		}[e.key];
		if (to === undefined || e.ctrlKey || e.metaKey || e.altKey) return;
		e.preventDefault();
		onpick?.(views[to].id);
		(e.currentTarget.parentElement?.children[to] as HTMLElement | undefined)?.focus();
	}
	const look = (on: boolean) =>
		cn(
			'inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2 text-[0.8125rem] whitespace-nowrap',
			on
				? 'bg-foreground/10 font-medium'
				: 'text-muted-foreground hover:bg-foreground/5 hover:text-foreground'
		);
</script>

{#snippet inside(v: View)}
	{#if v.icon}<v.icon class="size-3.5" aria-hidden="true" />{/if}
	{v.label}
	{#if v.n !== undefined}<span class="text-xs tabular-nums opacity-60">{v.n}</span>{/if}
	{#if v.wants}<span
			class="rounded-full bg-permission/15 px-1.5 text-[10px] leading-4 text-permission tabular-nums"
			title={v.wantsTitle}>{v.wants}</span
		>{/if}
{/snippet}

<div
	class={cn(
		'flex items-center gap-0.5',
		shell.phone && '-mx-1 flex-wrap',
		many && !shell.phone && 'order-last -ml-2 hidden basis-full @2xl/bar:flex'
	)}
	role={views[0]?.href ? 'navigation' : 'tablist'}
	aria-label={label}
>
	{#each views as v (v.id)}
		{#if v.href}
			<a href={v.href} class={look(v.id === now)} aria-current={v.id === now ? 'page' : undefined}
				>{@render inside(v)}</a
			>
		{:else}
			<button
				type="button"
				role="tab"
				aria-selected={v.id === now}
				tabindex={v.id === now ? 0 : -1}
				class={look(v.id === now)}
				data-testid="view-{v.id || 'all'}"
				onkeydown={onkey}
				onclick={() => onpick?.(v.id)}>{@render inside(v)}</button
			>
		{/if}
	{/each}
</div>
{#if many && !shell.phone}
	<DropdownMenu.Root>
		<DropdownMenu.Trigger>
			{#snippet child({ props })}
				<Button {...props} variant="secondary" size="sm" class="@2xl/bar:hidden" aria-label={label}
					>{open?.label ?? label} <ChevronDownIcon class="opacity-60" /></Button
				>
			{/snippet}
		</DropdownMenu.Trigger>
		<DropdownMenu.Content align="start" class="min-w-48">
			<DropdownMenu.RadioGroup
				value={now}
				onValueChange={(id) => {
					const v = views.find((x) => x.id === id);
					if (v?.href) void goto(v.href);
					else onpick?.(id);
				}}
			>
				{#each views as v (v.id)}
					<DropdownMenu.RadioItem value={v.id}>{@render inside(v)}</DropdownMenu.RadioItem>
				{/each}
			</DropdownMenu.RadioGroup>
		</DropdownMenu.Content>
	</DropdownMenu.Root>
{/if}
