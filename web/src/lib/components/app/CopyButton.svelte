<script lang="ts">
	// Copies, and says so in its own place: a tick for a moment, or a cross
	// where the browser refused. Every button that copies is this one; from
	// a menu it is `copyAndSay` (`lib/copied.ts`).
	import { onDestroy } from 'svelte';
	import CheckIcon from '@lucide/svelte/icons/check';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import XIcon from '@lucide/svelte/icons/x';
	import { Button, type ButtonProps } from '#lib/components/ui/button/index.js';
	import { cn, copyText } from '#lib/utils.js';

	let {
		text,
		label = undefined,
		what = 'Copy',
		oncopied = undefined,
		variant = label ? 'outline' : 'ghost',
		size = label ? 'xs' : 'icon-xs',
		class: className,
		...rest
	}: {
		/** What is copied; a function is asked at the click. */
		text: string | (() => string);
		/** Words beside the icon; without them it is the icon alone. */
		label?: string;
		/** The icon's name, for its tooltip and for a screen reader. */
		what?: string;
		oncopied?: () => void;
	} & Omit<ButtonProps, 'onclick' | 'children' | 'href'> = $props();

	const SHOWN_MS = 1600;
	let state = $state<'done' | 'refused' | null>(null);
	let timer: ReturnType<typeof setTimeout> | undefined;
	onDestroy(() => clearTimeout(timer));

	async function copy(e: MouseEvent) {
		e.stopPropagation();
		const ok = await copyText(typeof text === 'function' ? text() : text);
		state = ok ? 'done' : 'refused';
		clearTimeout(timer);
		timer = setTimeout(() => (state = null), SHOWN_MS);
		if (ok) oncopied?.();
	}
	const says = $derived(
		state === 'done' ? 'Copied' : state === 'refused' ? 'The browser refused the clipboard' : what
	);
</script>

<Button
	{variant}
	{size}
	class={cn(
		state === 'done' && 'text-your-turn hover:text-your-turn',
		state === 'refused' && 'text-critical hover:text-critical',
		className
	)}
	{...rest}
	aria-label={label ? undefined : says}
	title={state ? says : (rest.title ?? (label ? undefined : says))}
	data-copied={state}
	onclick={copy}
>
	{#if state === 'done'}<CheckIcon class="soft-pop" />
	{:else if state === 'refused'}<XIcon class="soft-pop" />
	{:else}<CopyIcon />{/if}
	{#if label}
		<!-- NOTE: both words keep their room, so nothing beside it moves -->
		<span class="grid text-left">
			<span class="col-start-1 row-start-1 {state ? 'invisible' : ''}">{label}</span>
			<span class="col-start-1 row-start-1 {state ? '' : 'invisible'}" aria-hidden={!state}
				>{state === 'refused' ? 'Refused' : 'Copied'}</span
			>
		</span>
	{/if}
	<span class="sr-only" role="status">{state ? says : ''}</span>
</Button>
