<script lang="ts">
	// A workspace on one machine: where it is there, how it stands, and what
	// can be done about it.
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import type { WorkspaceCard, WorkspaceMachine } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { stateDot } from '#lib/machines.js';
	import { machineLine, type MachineAct } from '#lib/workspace-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let { card, machine: m }: { card: WorkspaceCard; machine: WorkspaceMachine } = $props();

	const line = $derived(machineLine(m));
	const host = $derived(live.hosts.find((h) => h.name === m.host));
	/** What is offered beside the row; the rest is behind its three dots. */
	const shown = $derived(
		line.tone === 'asks'
			? line.acts
			: ['missing', 'not_there', 'left_out', 'to_make'].includes(m.state)
				? line.acts.slice(0, 1)
				: []
	);
	const rest = $derived(line.acts.filter((act) => !shown.includes(act)));
	const label = (act: MachineAct): string => {
		switch (act) {
			case 'use':
				return 'Use it…';
			case 'make':
				return m.state === 'waiting' ? 'Make it when it connects…' : 'Make it…';
			case 'pick':
				return m.state === 'missing' ? 'Find it…' : 'Elsewhere…';
			case 'leave_out':
				return 'Not on this machine…';
			case 'ask':
				return m.state === 'to_make' ? 'Do not make it…' : 'Use it here after all…';
		}
	};

	/** Each asks in a dialog first: it is about all that is in the workspace. */
	const run = (act: MachineAct) =>
		act === 'pick'
			? workspaces.ask('directory', card.id, m.host)
			: workspaces.ask('machine', card.id, m.host, act);
</script>

<li
	class="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-3 py-2 text-sm sm:grid-cols-[8rem_minmax(0,1fr)_auto] {line.tone ===
	'asks'
		? 'bg-warning/10'
		: ''}"
	data-testid="{card.id}-on-{m.host}"
>
	<span class="flex min-w-0 items-center gap-2">
		<i
			class="inline-block size-2 shrink-0 rounded-full {host
				? stateDot(host, live.now)
				: 'bg-muted-foreground'}"
			aria-hidden="true"
		></i>
		<a class="truncate font-medium hover:underline" href="/machines/{encodeURIComponent(m.host)}"
			>{m.host}</a
		>
	</span>
	<span
		class="col-span-2 row-start-2 flex min-w-0 flex-col pl-4 sm:col-span-1 sm:row-start-auto sm:pl-0"
	>
		{#if m.path && m.state !== 'left_out'}
			<span
				class="truncate font-mono text-xs {m.state === 'in_use'
					? ''
					: 'text-muted-foreground'} {m.state === 'missing' ? 'line-through' : ''}"
				title={m.path}>{m.path}</span
			>
		{/if}
		<span
			class="text-xs {line.tone === 'wrong'
				? 'text-destructive'
				: line.tone === 'asks'
					? ''
					: 'text-muted-foreground'}"
			>{line.text}{#if m.sync && (m.state === 'in_use' || m.state === 'found')}<span
					class="text-muted-foreground"
				>
					{m.sync.unit ? ' · synced' : ` · not synced: ${m.sync.why}`}</span
				>{/if}</span
		>
	</span>
	<span
		class="flex flex-wrap items-center gap-1.5 {line.tone === 'asks'
			? 'col-span-2 row-start-3 pt-1 pl-4 sm:col-span-1 sm:row-start-auto sm:p-0'
			: ''}"
	>
		{#each shown as act, n (act)}
			<Button
				variant={line.tone === 'asks' && n === 0 ? 'default' : 'outline'}
				size="xs"
				{...workspaces.off}
				onclick={() => run(act)}>{label(act)}</Button
			>
		{/each}
		{#if rest.length}
			<DropdownMenu.Root>
				<DropdownMenu.Trigger>
					{#snippet child({ props })}
						<Button
							variant="ghost"
							size="icon-xs"
							aria-label="{card.name} on {m.host}: more"
							{...props}><EllipsisIcon /></Button
						>
					{/snippet}
				</DropdownMenu.Trigger>
				<DropdownMenu.Content align="end" class="w-52">
					{#each rest as act (act)}
						<DropdownMenu.Item onSelect={() => run(act)} {...workspaces.off}
							>{label(act)}</DropdownMenu.Item
						>
					{/each}
				</DropdownMenu.Content>
			</DropdownMenu.Root>
		{/if}
	</span>
</li>
