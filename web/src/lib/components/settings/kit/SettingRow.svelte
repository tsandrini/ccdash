<script lang="ts">
	// One setting in a group: its name, a sentence on what it does, and its
	// control. The control sits beside the words; under them when it is
	// wide (a text, a list), and on a narrow screen unless it is small (a
	// switch). A changed setting offers its default back.
	import type { Snippet } from 'svelte';
	import { tick, untrack } from 'svelte';
	import { page } from '$app/state';
	import { cn } from '#lib/utils.js';
	import { groupOfRow } from './group.js';
	import ResetLink from './ResetLink.svelte';
	import SettingName from './SettingName.svelte';
	import Where from './Where.svelte';

	let {
		label,
		help = '',
		where,
		wide = false,
		small = false,
		changed = false,
		onreset,
		resetTitle,
		origin,
		error = '',
		locked,
		held,
		id,
		name,
		note,
		children
	}: {
		label: string;
		help?: string;
		/** Said on the row only where it differs from its group's. */
		where?: 'shared' | 'device' | 'file';
		/** The control goes under the words, at the row's full width. */
		wide?: boolean;
		/** The control is small: it stays beside the words on a narrow screen too. */
		small?: boolean;
		/** The value is not the default: Reset is offered. */
		changed?: boolean;
		onreset?: () => void;
		/** What Reset goes back to, when that is not the default. */
		resetTitle?: string;
		/** At a workspace or a project: where the value comes from. Everywhere:
		 * that a narrower place can have its own. */
		origin?: { text: string; own: boolean; title: string };
		/** Why the last change was not taken. */
		error?: string;
		/** Why this token cannot change the setting (a missing permission):
		 * the tooltip over its control, and Reset is off. The control itself
		 * is switched off by whoever draws it. */
		locked?: string;
		/** Why it cannot though it holds the permission: the value is every
		 * workspace's and the token is held to some. As `locked`, under the
		 * mark of what is off for what it acts on (`offBecause`). */
		held?: string;
		/** Names the row for tests and for a link to it (`#<id>`). */
		id?: string;
		/** The setting's identifier, shown beside its name: its key in the
		 * settings, or the key in a daemon's file. A click copies it. */
		name?: string;
		/** More words under the help: what a sentence cannot hold. */
		note?: Snippet;
		/** The control. */
		children: Snippet;
	} = $props();

	/** The address points at this row: its group unfolds, it is brought into view and marked. */
	const aimed = $derived(Boolean(id) && page.url.hash === `#${id}`);
	const group = groupOfRow();
	let row = $state<HTMLElement | null>(null);
	$effect(() => {
		if (!aimed) return;
		// NOTE: untracked, or folding the group again would unfold it at once
		untrack(() => group?.reveal());
		void tick().then(() => untrack(() => row)?.scrollIntoView({ block: 'center' }));
	});
</script>

<div
	bind:this={row}
	{id}
	class={cn(
		'-mx-3 flex gap-x-6 gap-y-2 px-3 py-3 transition-colors duration-700',
		aimed && 'bg-warning/15',
		wide ? 'flex-col' : small ? 'items-start' : 'flex-col sm:flex-row sm:items-start'
	)}
	data-testid="setting-row"
	data-setting={id}
>
	<div class="min-w-0 flex-1">
		<div class="flex flex-wrap items-center gap-x-2 gap-y-0.5">
			<span class="text-sm font-medium">{label}</span>
			{#if name}<SettingName {name} />{/if}
			{#if where}<Where {where} />{/if}
			{#if origin}
				<span
					class={cn(
						'shrink-0 rounded-full border px-1.5 py-px text-[0.7rem]',
						origin.own ? 'border-primary/40 bg-primary/10' : 'text-muted-foreground'
					)}
					title={origin.title}
					data-testid="setting-origin"
					data-own={origin.own}>{origin.text}</span
				>
			{/if}
			{#if changed && onreset}<ResetLink {onreset} title={resetTitle} {locked} {held} />{/if}
		</div>
		{#if help}<p class="mt-0.5 text-sm text-muted-foreground">{help}</p>{/if}
		{#if note}<div class="mt-1 text-xs text-muted-foreground">{@render note()}</div>{/if}
		{#if error}<p class="mt-1 text-xs text-destructive" role="alert">{error}</p>{/if}
	</div>
	<div
		class={cn('min-w-0', wide ? 'w-full' : small ? 'shrink-0' : 'sm:max-w-[55%] sm:shrink-0')}
		title={locked ?? held}
		data-denied={locked === undefined ? undefined : ''}
		data-off={locked === undefined && held !== undefined ? '' : undefined}
	>
		{@render children()}
	</div>
</div>
