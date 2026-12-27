<script lang="ts">
	// What runs under the session as lanes over time: a bar each from when it
	// started to when it was done, or to now. What ran side by side, what
	// waits for what and what takes long is seen without reading. A subagent's
	// opens it, a session's says what it does.
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import { fmtDuration, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import { going, type Kid } from '#lib/side-list.js';
	import { follow, lookedInto } from '#lib/agent-run.svelte.js';

	let { kids }: { kids: Kid[] } = $props();

	const MIN_SPAN = 30_000;
	/** So many lanes are shown with what is done; of more, only what goes. */
	const FEW = 8;
	let all = $state(false);
	let shown = $state<string | null>(null);

	const at = $derived(kids.filter((k) => k.turn !== 'rest').length);
	const listed = $derived(all || kids.length <= FEW ? kids : going(kids));
	const from = $derived(Math.min(...kids.map((k) => k.started)));
	const to = $derived(at ? live.now : Math.max(...kids.map((k) => k.ended ?? k.since)));
	const span = $derived(Math.max(to - from, MIN_SPAN));
	const pct = (ms: number) => Math.min(100, Math.max(0, (100 * ms) / span));
	const end = (k: Kid) => k.ended ?? live.now;
	const BAR = {
		permission: 'bg-permission',
		your_turn: 'bg-your-turn',
		working: 'bg-working',
		rest: 'bg-foreground/20'
	};
</script>

{#snippet bar(k: Kid)}
	<span class="flex min-w-0 items-center gap-1.5" style="padding-left:{k.depth * 0.875}rem">
		<Mark turn={k.turn} running={k.turn !== 'rest'} small />
		<span class="truncate {k.turn === 'rest' ? 'text-muted-foreground' : ''}">{k.title}</span>
	</span>
	<span
		class="relative order-3 col-span-2 mt-1 h-1.5 rounded-full bg-foreground/5 sm:order-none sm:col-span-1 sm:mt-0 sm:h-4 sm:rounded-sm"
	>
		<i
			class="absolute inset-y-0 min-w-1 rounded-full opacity-80 sm:rounded-sm {BAR[k.turn]}"
			style="left:{pct(k.started - from)}%;width:{pct(end(k) - k.started)}%"
		></i>
		{#if k.line && k.turn !== 'rest'}
			<span
				class="absolute inset-y-0 hidden items-center truncate px-1.5 text-[0.6875rem] sm:flex {pct(
					end(k) - k.started
				) > 45
					? 'text-white'
					: 'text-muted-foreground'}"
				style={pct(end(k) - k.started) > 45
					? `left:${pct(k.started - from)}%;right:0`
					: `right:${100 - pct(k.started - from)}%;left:0;justify-content:flex-end`}
				><span class="truncate">{k.line}</span></span
			>
		{/if}
	</span>
	<span class="text-right text-muted-foreground tabular-nums"
		>{fmtDuration(end(k) - k.started)}</span
	>
{/snippet}

<section class="flex flex-col text-xs" data-testid="lanes">
	<h4 class="flex items-baseline gap-2 pb-1 text-muted-foreground">
		<span class="font-medium text-foreground">Agents</span>
		<span class="tabular-nums"
			>{at ? `${at} of ${kids.length} at work` : `${plural(kids.length, 'agent')} done`}</span
		>
		<span class="ml-auto tabular-nums">{fmtDuration(to - from)}</span>
	</h4>
	{#if kids.length > FEW && (all || listed.length < kids.length)}
		<button
			type="button"
			class="flex items-center gap-1.5 rounded-sm py-1 text-left text-muted-foreground hover:bg-foreground/4 hover:text-foreground"
			aria-expanded={all}
			onclick={() => (all = !all)}
		>
			<ChevronRightIcon class="size-3 transition-transform {all ? 'rotate-90' : ''}" />
			{all ? 'Only what is at work' : `${kids.length - listed.length} done`}
		</button>
	{/if}
	{#each listed as k (k.id)}
		{@const open = shown === k.id}
		{@const lane = `grid grid-cols-[minmax(0,1fr)_3.5rem] items-center gap-x-3 rounded-sm py-1 text-left hover:bg-foreground/4 sm:grid-cols-[minmax(0,15rem)_minmax(0,1fr)_3.5rem] aria-[current]:bg-foreground/8`}
		{#if k.agent}
			<a
				href={k.href}
				onclick={(e) => follow(e, k.session, k.id)}
				class={lane}
				aria-current={lookedInto(k.session) === k.id ? 'true' : undefined}
				data-testid="lane"
				data-turn={k.turn}>{@render bar(k)}</a
			>
		{:else}
			<button
				type="button"
				class={lane}
				aria-expanded={open}
				onclick={() => (shown = open ? null : k.id)}
				data-testid="lane"
				data-turn={k.turn}>{@render bar(k)}</button
			>
		{/if}
		{#if open}
			<div
				class="mb-1 flex flex-col gap-1 border-l-2 border-border py-0.5 pl-3 text-muted-foreground"
				style="margin-left:{0.3125 + k.depth * 0.875}rem"
			>
				<p class="text-foreground/85">
					{k.line || (k.turn === 'rest' ? 'Ended without an answer' : 'Thinking')}
				</p>
				<p>
					Session · {#if k.tools}{plural(k.tools, 'tool')} ·
					{/if}<a class="text-primary hover:underline" href={k.href}>Open its chat</a>
				</p>
			</div>
		{/if}
	{/each}
</section>
