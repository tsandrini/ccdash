<script lang="ts">
	// The machines in New workspace: which of them get it, and the question
	// where a directory is there already.
	import type { WorkspaceMachine } from '#lib/api/types.js';
	import MachineChecks from '#lib/components/machines/MachineChecks.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import type { NewRow, Said } from '#lib/workspace-registry.js';
	import PlacePicker from './PlacePicker.svelte';

	let {
		id,
		start,
		machines,
		rows,
		said = $bindable({}),
		stale = false
	}: {
		/** The workspace's identifier: what its directory is called everywhere. */
		id: string;
		/** Where another place is looked for from. */
		start: string;
		machines: WorkspaceMachine[];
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

<MachineChecks
	what="workspace"
	testid="new-workspace-machines"
	{machines}
	{rows}
	{stale}
	ontick={(row, on) => say(row.host, on ? row.tick : row.untick)}
>
	{#snippet aside(row)}
		{#if row.connected && !row.fixed && !row.asks && elsewhere !== row.host}
			<Button variant="ghost" size="xs" type="button" onclick={() => (elsewhere = row.host)}
				>Elsewhere…</Button
			>
		{/if}
	{/snippet}
	{#snippet question(row)}
		{#if elsewhere !== row.host}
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
		{/if}
	{/snippet}
	{#snippet below(row)}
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
	{/snippet}
</MachineChecks>
