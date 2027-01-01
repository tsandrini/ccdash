<script lang="ts">
	// The last 24 hours: how long Claude worked, on how many prompts, and
	// the sessions it worked in longest, each with its day as a bar.
	import { untrack } from 'svelte';
	import { background, Unauthorized } from '#lib/api/client.js';
	import { fetchHistory } from '#lib/api/index.js';
	import type { History } from '#lib/api/types.js';
	import { ACTIVITY } from '#lib/session.js';
	import { fmtDuration, fmtTime, fmtUsd, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { bars, hours, SHOWN } from '#lib/now.js';
	import { scope } from '#lib/scope.svelte.js';
	import Section from './Section.svelte';

	const SPAN_MS = 24 * 3_600_000;
	const EVERY_MS = 120_000;
	const MOST = 5;
	const COLOR: Record<string, string> = {
		working: 'bg-working',
		permission: 'bg-permission',
		your_turn: 'bg-your-turn'
	};

	let data = $state.raw<History | null>(null);

	// NOTE: as text: the scope is a new object with every word from a machine
	const asked = $derived(JSON.stringify(scope.params()));

	async function load() {
		if (document.visibilityState !== 'visible') return;
		const mine = asked;
		try {
			const got = await fetchHistory({
				since: Math.round(live.now - SPAN_MS),
				...scope.params()
			});
			if (mine === asked) data = got;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
		}
	}

	$effect(() => {
		void asked;
		if (!live.ready) return;
		untrack(() => void load());
		const timer = setInterval(() => background(load), EVERY_MS);
		return () => clearInterval(timer);
	});

	const to = $derived(data?.until ?? 0);
	const from = $derived(to - SPAN_MS);
	const day = $derived(bars(data?.lanes ?? [], from, to, MOST));
	const marks = $derived(hours(from, to, 6));
	const short = (ms: number) => fmtDuration(Math.round(ms / 60_000) * 60_000);
	const name = (id: string, label: string) => live.sessions.get(id)?.title ?? label;
</script>

{#if data && day.bars.length}
	<Section title="Last 24 hours" href="/history" all="History" testid="now-day">
		<div class="flex flex-col gap-3 rounded-xl border bg-card p-3">
			<div>
				<p class="text-2xl font-semibold tracking-tight">{short(day.worked)}</p>
				<p class="text-xs text-muted-foreground">
					of work in {plural(day.bars.length + day.more, 'session')}, on {plural(
						data.prompts,
						'prompt'
					)}{data.cost_usd ? ` · ${fmtUsd(data.cost_usd)}` : ''}
				</p>
			</div>
			<div class="relative flex flex-col gap-2">
				{#each day.bars as b (b.id)}
					<a href="/sessions/{b.id}" class="group/bar flex flex-col gap-1">
						<span class="flex items-baseline gap-2 text-xs">
							<span class="min-w-0 truncate group-hover/bar:underline">{name(b.id, b.label)}</span>
							<span class="ml-auto shrink-0 text-muted-foreground tabular-nums"
								>{short(b.worked)}</span
							>
						</span>
						<span class="relative block h-2 rounded-sm bg-muted" aria-hidden="true">
							{#each b.parts as p, i (i)}
								<i
									class="absolute inset-y-0 rounded-[2px] {COLOR[p.activity]}"
									style:left="{p.left}%"
									style:width="max({p.width}%, 2px)"
									title="{ACTIVITY[p.activity].label} from {fmtTime(
										from + (p.left / 100) * SPAN_MS
									)} for {short((p.width / 100) * SPAN_MS)}"
								></i>
							{/each}
						</span>
					</a>
				{/each}
				<div class="relative h-3.5 text-[0.6875rem] text-muted-foreground tabular-nums">
					{#each marks as m (m.at)}
						<span
							class="absolute -translate-x-1/2 whitespace-nowrap {m.left < 8 || m.left > 92
								? 'hidden'
								: ''}"
							style:left="{m.left}%">{fmtTime(m.at)}</span
						>
					{/each}
				</div>
			</div>
			<p class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
				{#each SHOWN as a (a)}
					<span class="inline-flex items-center gap-1.5"
						><i class="size-2 rounded-[2px] {COLOR[a]}" aria-hidden="true"></i>{ACTIVITY[a]
							.label}</span
					>
				{/each}
				{#if day.more}<span class="ml-auto">and {day.more} more</span>{/if}
			</p>
		</div>
	</Section>
{/if}
