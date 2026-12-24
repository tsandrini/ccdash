<script lang="ts">
	// When a list's rows are from, as one of its filters: a button that says
	// the range and opens the form (a popover, on a phone a sheet from
	// below). With a range picked, the arrows move it by its own length
	// (forward only up to now) and the last button makes it twice as long.
	import { onMount } from 'svelte';
	import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import ClockIcon from '@lucide/svelte/icons/clock';
	import ZoomOutIcon from '@lucide/svelte/icons/zoom-out';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Popover from '#lib/components/ui/popover/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { rangeState } from '#lib/range.svelte.js';
	import {
		rangeLabel,
		rangeOf,
		rangeText,
		shiftRange,
		zoomOut,
		type RangeText,
		type TimeRange
	} from '#lib/time-range.js';
	import { cn } from '#lib/utils.js';
	import TimeRangeForm from './TimeRangeForm.svelte';

	let {
		from = $bindable(''),
		to = $bindable(''),
		label = 'Any time',
		title,
		onchange
	}: {
		/** The range as a page's view keeps it (`rangeText`); two empty texts are any time. */
		from?: string;
		to?: string;
		/** What the button says while no range is picked. */
		label?: string;
		/** What of a row the range is about. */
		title?: string;
		/** Called after the range changed from here. */
		onchange?: (range: RangeText) => void;
	} = $props();

	let open = $state(false);
	let touch = $state(false);
	let sheet = $state<HTMLElement | null>(null);

	onMount(() => {
		const mq = matchMedia('(max-width: 640px)');
		const read = () => (touch = mq.matches);
		read();
		mq.addEventListener('change', read);
		return () => mq.removeEventListener('change', read);
	});

	const value = $derived(rangeOf({ from, to }));
	const forward = $derived(value && shiftRange(value, 1, rangeState.now()));

	function set(range: TimeRange | null) {
		open = false;
		const text = rangeText(range);
		[from, to] = [text.from, text.to];
		onchange?.(text);
	}
	const shift = (by: 1 | -1) => {
		const moved = value && shiftRange(value, by, rangeState.now());
		if (moved) set(moved);
	};
</script>

{#snippet trigger(props: Record<string, unknown>)}
	<Button
		{...props}
		variant="outline"
		size="sm"
		class={cn(
			'h-8 min-w-0 gap-1.5',
			value ? 'rounded-none border-primary/50 px-2 font-semibold' : 'border-dashed'
		)}
		{title}
		data-testid="range-open"
	>
		<ClockIcon class="size-3.5 text-muted-foreground" />
		<span class="truncate tabular-nums" data-testid="range-label"
			>{value ? rangeLabel(value, rangeState.now()) : label}</span
		>
	</Button>
{/snippet}

<div class="inline-flex max-w-full min-w-0 items-center" role="group" aria-label="Time range">
	{#if value}
		<Button
			variant="outline"
			size="icon-sm"
			class="h-8 w-7 rounded-r-none border-r-0 border-primary/50"
			aria-label="Move the range back"
			title="Back by its length"
			onclick={() => shift(-1)}><ChevronLeftIcon /></Button
		>
	{/if}
	{#if touch}
		<Sheet.Root bind:open>
			<Sheet.Trigger>
				{#snippet child({ props })}{@render trigger(props)}{/snippet}
			</Sheet.Trigger>
			<!-- NOTE: focus on the sheet itself; in the first field it opens the phone's date picker -->
			<Sheet.Content
				side="bottom"
				bind:ref={sheet}
				class="max-h-[90dvh] overflow-y-auto"
				onOpenAutoFocus={(event) => {
					event.preventDefault();
					sheet?.focus();
				}}
			>
				<Sheet.Header>
					<Sheet.Title>Time range</Sheet.Title>
					<Sheet.Description class="sr-only">Quick ranges or an exact one</Sheet.Description>
				</Sheet.Header>
				<div class="px-4 pb-4"><TimeRangeForm {value} touch onapply={set} /></div>
			</Sheet.Content>
		</Sheet.Root>
	{:else}
		<Popover.Root bind:open>
			<Popover.Trigger>
				{#snippet child({ props })}{@render trigger(props)}{/snippet}
			</Popover.Trigger>
			<Popover.Content align="start" class="w-auto p-3">
				<TimeRangeForm {value} onapply={set} />
			</Popover.Content>
		</Popover.Root>
	{/if}
	{#if value}
		<Button
			variant="outline"
			size="icon-sm"
			class="h-8 w-7 rounded-none border-l-0 border-primary/50"
			aria-label="Move the range forward"
			title="Forward by its length"
			disabled={!forward}
			onclick={() => shift(1)}><ChevronRightIcon /></Button
		>
		<Button
			variant="outline"
			size="icon-sm"
			class="h-8 w-7 rounded-l-none border-l-0 border-primary/50"
			aria-label="Twice as long"
			title="Twice as long"
			onclick={() => value && set(zoomOut(value, rangeState.now()))}><ZoomOutIcon /></Button
		>
	{/if}
</div>
