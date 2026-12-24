<script lang="ts">
	// One row of the pane: icon, name, and how many things in it want the
	// owner, in the attention colour.
	import type { Component } from 'svelte';
	import { cn } from '#lib/utils.js';

	let {
		href,
		label,
		icon: Icon,
		active = false,
		wants = 0,
		onclick
	}: {
		href: string;
		label: string;
		icon: Component;
		active?: boolean;
		wants?: number;
		onclick?: () => void;
	} = $props();
</script>

<a
	{href}
	{onclick}
	aria-current={active ? 'page' : undefined}
	class={cn(
		'flex items-center gap-2.5 rounded-md px-2.5 py-2.5 text-sm text-sidebar-foreground/80 transition-colors hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground md:py-1.5',
		active &&
			'bg-sidebar-foreground/8 font-medium text-sidebar-foreground hover:bg-sidebar-foreground/8'
	)}
>
	<Icon class={cn('size-4 shrink-0', active ? 'opacity-100' : 'opacity-70')} />
	<span class="min-w-0 flex-1 truncate">{label}</span>
	{#if wants}
		<span
			class="rounded-full bg-permission/15 px-1.5 text-xs font-medium text-permission tabular-nums"
			title="{wants} need you">{wants}</span
		>
	{/if}
</a>
