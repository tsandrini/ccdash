<script lang="ts">
	// Where a workspace is on a machine that does not have it, or has it no
	// more. Nothing is moved: a directory that is still where it was is not
	// given up for another one.
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { parentDir, sentence } from '#lib/workspace-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';
	import type { MachineChoice } from '#lib/api/types.js';
	import PlacePicker from './PlacePicker.svelte';

	let {
		open = $bindable(false),
		ws,
		host
	}: { open?: boolean; ws: string; host: string } = $props();

	let busy = $state(false);
	let error = $state('');

	const name = $derived(live.wsName(ws));
	const machine = $derived(workspaces.get(ws)?.machines.find((m) => m.host === host));
	const missing = $derived(machine?.state === 'missing');

	$effect(() => {
		if (open) error = '';
	});

	async function choose(choice: MachineChoice) {
		busy = true;
		error = await workspaces.say(ws, host, choice);
		busy = false;
		if (!error) open = false;
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content
		class="flex max-h-[min(92dvh,52rem)] flex-col gap-4 overflow-y-auto sm:max-w-lg"
		data-testid="workspace-directory"
	>
		<Dialog.Header>
			<Dialog.Title
				>{missing ? `Find ${name} on ${host}` : `Where ${name} is on ${host}`}</Dialog.Title
			>
			<Dialog.Description>
				{#if missing}
					It was in <span class="font-mono break-all">{machine?.path}</span> and is gone from there. If
					you moved it, go to where it is now.
				{:else}
					Go to the directory it lies in. It is called <span class="font-mono">{ws}</span> on every machine.
				{/if}
			</Dialog.Description>
		</Dialog.Header>
		{#if open && host}
			{#key `${ws} ${host}`}
				<PlacePicker
					{host}
					id={ws}
					start={parentDir(workspaces.get(ws)?.usual ?? '') ?? '~'}
					{busy}
					onchoose={choose}
					oncancel={() => (open = false)}
				/>
			{/key}
		{/if}
		{#if error}<p class="text-sm text-destructive" role="alert">{sentence(error)}</p>{/if}
	</Dialog.Content>
</Dialog.Root>
