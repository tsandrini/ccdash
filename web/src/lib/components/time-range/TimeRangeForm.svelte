<script lang="ts">
	// The body of a list's range picker: an exact from and to, and the quick
	// ranges, which move with the clock and are searched by name. The two
	// inputs are the browser's own (a phone brings its wheels, a desk its
	// calendar) and speak the device's local time.
	import { untrack } from 'svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { folded, hasWords, searchWords } from '#lib/match.js';
	import { rangeState } from '#lib/range.svelte.js';
	import {
		PRESETS,
		PROBLEM,
		deviceZone,
		fromInputValue,
		rangeProblem,
		resolveRange,
		sameRange,
		toInputValue,
		type TimeRange
	} from '#lib/time-range.js';
	import { cn } from '#lib/utils.js';

	let {
		value,
		touch = false,
		onapply
	}: {
		/** The range in effect; null is any time. */
		value: TimeRange | null;
		/** Under a finger: taller targets, the quick ranges first. */
		touch?: boolean;
		onapply: (range: TimeRange | null) => void;
	} = $props();

	const MINUTE = 60_000;
	const zone = deviceZone() ?? 'the device’s';

	// NOTE: the form opens on the range in effect and is edited from there
	const span = untrack(() => value && resolveRange(value, rangeState.now()));
	let from = $state(span ? toInputValue(span.from) : '');
	let to = $state(span ? toInputValue(span.to) : '');
	let search = $state('');
	let refused = $state('');

	const words = $derived(searchWords(search));
	const presets = $derived(PRESETS.filter((p) => hasWords(folded(p.label), words)));

	function apply(event: SubmitEvent) {
		event.preventDefault();
		const [start, end] = [fromInputValue(from), fromInputValue(to)];
		const problem = rangeProblem(start, end, rangeState.now());
		if (problem || start === null || end === null) refused = PROBLEM[problem ?? 'incomplete'];
		else onapply({ kind: 'absolute', from: start, to: end });
	}

	/** The clock's minute, rounded up so that the newest is inside. */
	function untilNow() {
		to = toInputValue(Math.ceil(rangeState.now() / MINUTE) * MINUTE);
		refused = '';
	}
</script>

<div class={cn('flex gap-4', touch ? 'flex-col-reverse' : 'flex-col sm:flex-row')}>
	<form class={cn('flex flex-col gap-2', !touch && 'sm:w-60')} onsubmit={apply}>
		<h3 class="text-xs font-medium text-muted-foreground">Exact range</h3>
		<label class="flex flex-col gap-1 text-xs text-muted-foreground">
			From
			<Input
				type="datetime-local"
				bind:value={from}
				oninput={() => (refused = '')}
				class={cn('text-foreground', touch ? 'h-11' : 'h-8 text-xs')}
				data-testid="range-from"
			/>
		</label>
		<label class="flex flex-col gap-1 text-xs text-muted-foreground">
			To
			<Input
				type="datetime-local"
				bind:value={to}
				oninput={() => (refused = '')}
				class={cn('text-foreground', touch ? 'h-11' : 'h-8 text-xs')}
				data-testid="range-to"
			/>
		</label>
		<p class="text-xs text-muted-foreground">Local time ({zone})</p>
		{#if refused}
			<p class="text-xs text-critical" role="alert" data-testid="range-refused">{refused}</p>
		{/if}
		<div class="mt-1 flex gap-2">
			<Button
				type="button"
				variant="outline"
				size="sm"
				class={cn('flex-1', touch && 'h-11')}
				onclick={untilNow}>Until now</Button
			>
			<Button
				type="submit"
				size="sm"
				class={cn('flex-1', touch && 'h-11')}
				data-testid="range-apply">Apply</Button
			>
		</div>
		<Button
			type="button"
			variant="ghost"
			size="sm"
			class={cn(touch && 'h-11')}
			disabled={value === null}
			onclick={() => onapply(null)}
			data-testid="range-clear">Any time</Button
		>
	</form>

	<div
		class={cn(
			'flex flex-col gap-1.5',
			!touch && 'border-t pt-3 sm:w-52 sm:border-t-0 sm:border-l sm:pt-0 sm:pl-4'
		)}
	>
		<h3 class="text-xs font-medium text-muted-foreground">Quick ranges</h3>
		<Input
			type="search"
			class={cn(touch ? 'h-11' : 'h-8 text-xs')}
			placeholder="Search quick ranges"
			aria-label="Search quick ranges"
			bind:value={search}
		/>
		<div
			class={cn(
				'overflow-y-auto',
				touch ? 'grid max-h-[34dvh] grid-cols-2 gap-1.5' : 'flex max-h-56 flex-col'
			)}
		>
			{#each presets as preset (preset.id)}
				{@const on = sameRange(value, preset.range)}
				<Button
					variant={on ? 'secondary' : touch ? 'outline' : 'ghost'}
					size="sm"
					class={cn('shrink-0 justify-start font-normal', touch && 'h-11 whitespace-normal')}
					aria-pressed={on}
					onclick={() => onapply(preset.range)}
					data-preset={preset.id}>{preset.label}</Button
				>
			{:else}
				<p class="px-2 py-1 text-xs text-muted-foreground">No such quick range.</p>
			{/each}
		</div>
	</div>
</div>
