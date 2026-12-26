<script lang="ts">
	// The machines in New workspace: which of them get it, and the question
	// where a directory is there already.
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import type { NewRow, Said } from '#lib/workspace-registry.js';
	import PlacePicker from './PlacePicker.svelte';

	let {
		id,
		start,
		rows,
		said = $bindable({}),
		stale = false
	}: {
		/** The workspace's identifier: what its directory is called everywhere. */
		id: string;
		/** Where another place is looked for from. */
		start: string;
		rows: NewRow[];
		/** What the owner said, by machine. */
		said?: Record<string, Said>;
		/** The rows are of the directory typed before. */
		stale?: boolean;
	} = $props();

	/** The machine another directory is picked on. */
	let elsewhere = $state('');

	const say = (host: string, what: Said) => (said = { ...said, [host]: what });
</script>

<ul
	class="divide-y rounded-lg border bg-card text-sm transition-opacity {stale ? 'opacity-60' : ''}"
	data-testid="new-workspace-machines"
>
	{#each rows as row (row.host)}
		<li
			class="flex flex-col gap-2 px-3 py-2 first:rounded-t-lg last:rounded-b-lg {row.asks
				? 'bg-warning/10'
				: ''}"
			data-testid="new-on-{row.host}"
		>
			<div class="flex items-start gap-2.5">
				<Checkbox
					class="mt-0.5"
					checked={row.on}
					indeterminate={row.asks}
					disabled={row.fixed}
					onCheckedChange={(on) => say(row.host, on === true ? row.tick : row.untick)}
					aria-label="{row.host} has it"
				/>
				<div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1">
					<span class="font-medium">{row.host}</span>
					<span class="min-w-0 {row.asks ? '' : 'text-muted-foreground'}">{row.text}</span>
					{#if row.path}
						<span class="w-full truncate font-mono text-xs text-muted-foreground" title={row.path}
							>{row.path}</span
						>
					{/if}
				</div>
				{#if row.connected && !row.fixed && !row.asks && elsewhere !== row.host}
					<Button variant="ghost" size="xs" type="button" onclick={() => (elsewhere = row.host)}
						>Elsewhere…</Button
					>
				{/if}
			</div>
			{#if row.asks && elsewhere !== row.host}
				<div class="flex flex-wrap items-center gap-2 pl-6.5">
					<span class="text-xs">Is it this workspace?</span>
					<Button size="xs" type="button" onclick={() => say(row.host, { do: 'use' })}
						>Yes, use it</Button
					>
					<Button variant="outline" size="xs" type="button" onclick={() => (elsewhere = row.host)}
						>Elsewhere…</Button
					>
					<Button
						variant="outline"
						size="xs"
						type="button"
						onclick={() => say(row.host, { do: 'leave_out' })}>No, leave {row.host} out</Button
					>
				</div>
			{/if}
			{#if elsewhere === row.host}
				<div class="pl-6.5">
					<PlacePicker
						host={row.host}
						{id}
						{start}
						onchoose={(choice) => {
							say(row.host, choice);
							elsewhere = '';
						}}
						oncancel={() => (elsewhere = '')}
					/>
				</div>
			{/if}
		</li>
	{/each}
</ul>
