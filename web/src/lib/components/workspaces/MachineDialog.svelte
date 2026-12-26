<script lang="ts">
	// Asked before a machine does something about a workspace: what follows
	// from it, in a line each.
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { machineConfirm, sentence, type MachineSay } from '#lib/workspace-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let {
		open = $bindable(false),
		ws,
		host,
		act
	}: { open?: boolean; ws: string; host: string; act: MachineSay } = $props();

	let busy = $state(false);
	let error = $state('');

	const machine = $derived(workspaces.get(ws)?.machines.find((m) => m.host === host));
	const said = $derived(machine && machineConfirm(act, machine, live.wsName(ws)));

	$effect(() => {
		if (open) error = '';
	});

	async function confirm() {
		if (busy) return;
		busy = true;
		error = await workspaces.say(ws, host, { do: act });
		busy = false;
		if (!error) open = false;
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="flex flex-col gap-4 sm:max-w-lg" data-testid="workspace-machine">
		{#if said}
			<Dialog.Header>
				<Dialog.Title>{said.title}</Dialog.Title>
				<Dialog.Description class="sr-only">What follows from it</Dialog.Description>
			</Dialog.Header>
			<ul class="flex list-disc flex-col gap-1 pl-5 text-sm">
				{#each said.lines as line (line)}<li class="[overflow-wrap:anywhere]">{line}</li>{/each}
			</ul>
			{#if error}<p class="text-sm text-destructive" role="alert">{sentence(error)}</p>{/if}
			<Dialog.Footer>
				<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
				<Button
					variant={act === 'leave_out' ? 'destructive' : 'default'}
					disabled={busy}
					{...workspaces.off}
					onclick={confirm}>{said.button}</Button
				>
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
