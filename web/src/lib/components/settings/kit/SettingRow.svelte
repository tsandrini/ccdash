<script lang="ts">
	// One setting in a group: its name, a sentence on what it does, and its
	// control. The control sits beside the words; under them when it is
	// wide (a text, a list), and on a narrow screen unless it is small (a
	// switch). A changed setting offers its default back.
	import type { Snippet } from 'svelte';
	import { cn } from '#lib/utils.js';
	import Where from './Where.svelte';

	let {
		label,
		help = '',
		where,
		wide = false,
		small = false,
		changed = false,
		onreset,
		error = '',
		id,
		note,
		children
	}: {
		label: string;
		help?: string;
		/** Said on the row only where it differs from its group's. */
		where?: 'shared' | 'device';
		/** The control goes under the words, at the row's full width. */
		wide?: boolean;
		/** The control is small: it stays beside the words on a narrow screen too. */
		small?: boolean;
		/** The value is not the default: Reset is offered. */
		changed?: boolean;
		onreset?: () => void;
		/** Why the last change was not taken. */
		error?: string;
		/** Names the row for tests and links. */
		id?: string;
		/** More words under the help: what a sentence cannot hold. */
		note?: Snippet;
		/** The control. */
		children: Snippet;
	} = $props();
</script>

<div
	class={cn(
		'flex gap-x-6 gap-y-2 py-3',
		wide ? 'flex-col' : small ? 'items-start' : 'flex-col sm:flex-row sm:items-start'
	)}
	data-testid="setting-row"
	data-setting={id}
>
	<div class="min-w-0 flex-1">
		<div class="flex flex-wrap items-center gap-x-2 gap-y-0.5">
			<span class="text-sm font-medium">{label}</span>
			{#if where}<Where {where} />{/if}
			{#if changed && onreset}
				<button
					type="button"
					class="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
					title="Back to its default"
					data-testid="setting-reset"
					onclick={onreset}>Reset</button
				>
			{/if}
		</div>
		{#if help}<p class="mt-0.5 text-sm text-muted-foreground">{help}</p>{/if}
		{#if note}<div class="mt-1 text-xs text-muted-foreground">{@render note()}</div>{/if}
		{#if error}<p class="mt-1 text-xs text-destructive" role="alert">{error}</p>{/if}
	</div>
	<div class={cn('min-w-0', wide ? 'w-full' : small ? 'shrink-0' : 'sm:max-w-[55%] sm:shrink-0')}>
		{@render children()}
	</div>
</div>
