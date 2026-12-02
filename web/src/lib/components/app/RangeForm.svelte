<script lang="ts">
	// The range picker's form: quick ranges, then an exact from–to in local
	// time. A "to" at the current minute makes the range reach now.
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { fmtFullDate } from '#lib/format.js';
	import { kept } from '#lib/kept.svelte.js';
	import {
		dayStart,
		fromInputValue,
		MINUTE,
		problemText,
		quickLabel,
		rangeProblem,
		resolveRange,
		sameRange,
		toInputValue,
		untilNow,
		type Range
	} from '#lib/range.js';
	import { rangeState } from '#lib/range.svelte.js';

	let { value, quick, onapply }: { value: Range; quick: Range[]; onapply: (r: Range) => void } =
		$props();

	// the form opens on the current range and is edited from there
	// svelte-ignore state_referenced_locally
	const span = resolveRange(value, rangeState.now());
	let from = $state(toInputValue(span.from));
	let to = $state(toInputValue(span.to));
	let error = $state('');
	const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;

	// Where the history starts, for a page that reaches as far back as it is kept.
	$effect(() => {
		if (rangeState.limits.backMinutes === null) kept.want();
	});
	const starts = $derived(rangeState.limits.backMinutes === null ? kept.value?.since : null);
	/** Everything kept, when the page shows a span that long. */
	const everything = $derived.by((): Range | null => {
		if (!starts) return null;
		const all = untilNow(dayStart(starts), rangeState.now());
		const days = all.kind === 'days' ? all.days : 0;
		return days > 30 && days <= rangeState.maxMinutes / 1440 ? all : null;
	});

	function submit(event: SubmitEvent) {
		event.preventDefault();
		const now = rangeState.now();
		const f = fromInputValue(from);
		const t = fromInputValue(to);
		const problem = rangeProblem(f, t, now, rangeState.limits);
		if (problem || f === null || t === null) {
			error = problemText(problem ?? 'incomplete', rangeState.limits);
			return;
		}
		onapply(
			t >= Math.floor(now / MINUTE) * MINUTE
				? untilNow(f, now)
				: { kind: 'absolute', from: f, to: t }
		);
	}
</script>

<div class="flex flex-col gap-3">
	<section class="flex flex-col gap-1.5">
		<h3 class="text-xs font-medium text-muted-foreground">Quick ranges</h3>
		<div class="grid grid-cols-2 gap-1">
			{#each quick as r (quickLabel(r))}
				{@const on = sameRange(r, value)}
				<Button
					variant={on ? 'secondary' : 'ghost'}
					size="sm"
					class="justify-start font-normal"
					aria-pressed={on}
					onclick={() => onapply(r)}>{quickLabel(r)}</Button
				>
			{/each}
			{#if everything && !quick.some((r) => sameRange(r, everything))}
				{@const on = sameRange(everything, value)}
				<Button
					variant={on ? 'secondary' : 'ghost'}
					size="sm"
					class="justify-start font-normal"
					aria-pressed={on}
					title="Since {fmtFullDate(starts ?? 0)}, where the history starts"
					onclick={() => onapply(everything)}>Everything kept</Button
				>
			{/if}
		</div>
	</section>
	<form onsubmit={submit} class="flex flex-col gap-2 border-t pt-3">
		<h3 class="text-xs font-medium text-muted-foreground">Absolute range</h3>
		<label class="flex items-center gap-2 text-xs">
			<span class="w-10">From</span>
			<Input
				type="datetime-local"
				bind:value={from}
				oninput={() => (error = '')}
				class="h-8 text-xs"
			/>
		</label>
		<label class="flex items-center gap-2 text-xs">
			<span class="w-10">To</span>
			<Input
				type="datetime-local"
				bind:value={to}
				oninput={() => (error = '')}
				class="h-8 text-xs"
			/>
		</label>
		<p class="text-xs text-muted-foreground">
			Local time ({zone}){#if starts}. The history starts {fmtFullDate(starts)}.{/if}
		</p>
		{#if error}<p class="text-xs text-critical" role="alert">{error}</p>{/if}
		<div class="flex justify-end gap-2">
			<Button
				type="button"
				variant="ghost"
				size="sm"
				onclick={() => {
					to = toInputValue(Math.ceil(rangeState.now() / MINUTE) * MINUTE);
					error = '';
				}}>Until now</Button
			>
			<Button type="submit" size="sm">Apply</Button>
		</div>
	</form>
</div>
