<script lang="ts">
	// The machines in New project: which of them make it or have it, how its
	// files get to the others, and the question where a directory of the
	// name is there already.
	import type { ProjectMachine } from '#lib/api/types.js';
	import MachineChecks from '#lib/components/machines/MachineChecks.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { machinesText } from '#lib/machine-files.js';
	import type { ProjectRow, ProjectSay } from '#lib/project-machines.js';

	let {
		ws,
		existing,
		machines,
		without,
		rows,
		said = $bindable({}),
		stale = false
	}: {
		ws: string;
		/** It is made of a directory that is there. */
		existing: boolean;
		machines: ProjectMachine[];
		/** The machines that do not have the workspace. */
		without: string[];
		rows: ProjectRow[];
		/** What the owner said, by machine. */
		said?: Record<string, ProjectSay>;
		stale?: boolean;
	} = $props();

	const say = (host: string, what: ProjectSay) => (said = { ...said, [host]: what });
</script>

<MachineChecks
	what="project"
	testid="new-project-machines"
	{machines}
	{rows}
	{stale}
	ontick={(row, on) =>
		say(
			row.host,
			on ? (machines.find((m) => m.host === row.host)?.state === 'there' ? 'use' : 'make') : 'no'
		)}
>
	{#snippet question(row)}
		<span class="text-xs">Is it this project?</span>
		<Button size="xs" type="button" onclick={() => say(row.host, 'use')}>Yes, it is</Button>
		<span class="text-xs text-muted-foreground"
			>{existing
				? 'If not, rename one of the two directories first: a name is one project on every machine.'
				: 'If not, take another name: a name is one project on every machine.'}</span
		>
	{/snippet}
	{#snippet foot()}
		{#if without.length}
			<p class="text-xs text-muted-foreground" data-testid="new-project-without">
				{live.wsName(ws)} is not on {machinesText(without)}, so nothing of it can be there.
			</p>
		{/if}
	{/snippet}
</MachineChecks>
