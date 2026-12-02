<script lang="ts">
	// Settings › History: what the hub keeps of the past, since when, how
	// large it is, and what would give it an age. Nothing goes by age
	// unless the hub's configuration says so.
	import { Button } from '#lib/components/ui/button/index.js';
	import { fmtBytes, fmtDuration, fmtFullDate, fmtStamp } from '#lib/format.js';
	import { kept } from '#lib/kept.svelte.js';
	import { live } from '#lib/live/store.svelte.js';

	const PARTS: [string, string, string][] = [
		['texts', 'Texts', 'Prompts, replies, tool output: what a conversation shows'],
		['numbers', 'Numbers', 'What History and Analytics sum up, without the texts'],
		['knowledge', 'Knowledge', 'Memories, issues, progress, documents'],
		['sync', 'Sync', 'What the state and workspace syncs remember'],
		['other', 'Other', 'Devices, drafts, attachments and the rest']
	];

	$effect(() => {
		if (live.ready) kept.want();
	});

	const k = $derived(kept.value);
	const parts = $derived(
		k?.tables
			? PARTS.map(([id, label, what]) => ({
					id,
					label,
					what,
					bytes: k.tables!.filter((t) => t.part === id).reduce((n, t) => n + t.bytes, 0),
					tables: k.tables!.filter((t) => t.part === id && t.bytes > 0)
				})).filter((p) => p.bytes > 0)
			: []
	);
	const age = (days: number) => (days ? `${days} days` : 'for good');
</script>

<section class="flex flex-col gap-2" data-testid="settings-history">
	<h2 class="text-base font-semibold">What the hub keeps</h2>
	{#if kept.failed}
		<p class="text-sm text-destructive" role="alert">{kept.failed}</p>
	{:else if !k}
		<p class="text-sm text-muted-foreground">Loading…</p>
	{:else}
		<dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
			<dt class="text-muted-foreground">History since</dt>
			<dd>
				{#if k.since}
					{fmtFullDate(k.since)}
					<span class="text-muted-foreground">· {fmtDuration(live.now - k.since)} ago</span>
				{:else}
					<span class="text-muted-foreground">nothing recorded yet</span>
				{/if}
			</dd>
			{#if k.texts_since}
				<dt class="text-muted-foreground">Texts since</dt>
				<dd>{fmtFullDate(k.texts_since)}</dd>
			{/if}
			<dt class="text-muted-foreground">Kept</dt>
			<dd>
				{age(
					k.retention_days
				)}{#if k.text_days && (!k.retention_days || k.text_days < k.retention_days)}; the texts {k.text_days}
					days{/if}
			</dd>
			<dt class="text-muted-foreground">Holds</dt>
			<dd>
				{k.sessions.toLocaleString()} sessions, {k.events.toLocaleString()} events
			</dd>
			<dt class="text-muted-foreground">Database</dt>
			<dd>{fmtBytes(k.bytes)}</dd>
		</dl>
		<p class="text-xs text-muted-foreground">
			Nothing is deleted by age unless the hub's configuration sets one:
			<code class="font-mono">store.retention_days</code> for everything,
			<code class="font-mono">store.text_days</code> for the texts alone, which keeps a session's numbers
			for History and Analytics after its conversation is gone.
		</p>
	{/if}
</section>

{#if k}
	<section class="flex flex-col gap-2">
		<h2 class="text-base font-semibold">Where the space goes</h2>
		{#if parts.length}
			<ul class="flex flex-col gap-1.5 text-sm" data-testid="history-parts">
				{#each parts as p (p.id)}
					<li class="flex flex-col">
						<span class="flex items-baseline gap-2">
							<span class="font-medium">{p.label}</span>
							<span class="tabular-nums">{fmtBytes(p.bytes)}</span>
							<span class="text-xs text-muted-foreground">{p.what}</span>
						</span>
						<span class="text-xs text-muted-foreground">
							{p.tables
								.slice(0, 6)
								.map((t) => `${t.name} ${fmtBytes(t.bytes)}`)
								.join(' · ')}
						</span>
					</li>
				{/each}
			</ul>
		{:else}
			<p class="text-sm text-muted-foreground">
				Not measured yet. Measuring reads the whole database once.
			</p>
		{/if}
		<span class="flex items-center gap-2">
			<Button
				variant="outline"
				size="sm"
				disabled={kept.loading}
				data-testid="history-measure"
				onclick={() => kept.load(true)}
			>
				{kept.loading ? 'Measuring…' : k.tables ? 'Measure again' : 'Measure'}
			</Button>
			{#if k.measured_at}
				<span class="text-xs text-muted-foreground">Measured {fmtStamp(k.measured_at)}</span>
			{/if}
		</span>
	</section>
{/if}
