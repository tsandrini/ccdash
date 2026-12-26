<script lang="ts">
	// Renaming a workspace: what it is called, and nothing else. Its
	// identifier, its directories and all that is in it stay.
	import { Unauthorized } from '#lib/api/client.js';
	import { renameWorkspace } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { nameProblem, sentence } from '#lib/workspace-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let { open = $bindable(false), ws }: { open?: boolean; ws: string } = $props();

	let to = $state('');
	let busy = $state(false);
	let error = $state('');

	$effect(() => {
		if (!open) return;
		to = live.wsName(ws);
		error = '';
		void workspaces.load();
	});

	const name = $derived(to.trim());
	const now = $derived(live.wsName(ws));
	const blocked = $derived(
		name === now || !name ? 'Type the new name.' : nameProblem(name, workspaces.cards, ws)
	);

	async function rename() {
		if (blocked || busy) return;
		busy = true;
		error = '';
		try {
			await renameWorkspace(ws, name);
			open = false;
			void workspaces.load();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="sm:max-w-lg" data-testid="rename-workspace">
		<Dialog.Header>
			<Dialog.Title>Rename {now}</Dialog.Title>
			<Dialog.Description>
				What it is called in ccdash. Its directories, notes and links stay as they are.
			</Dialog.Description>
		</Dialog.Header>
		<form
			class="flex flex-col gap-3"
			onsubmit={(e) => {
				e.preventDefault();
				void rename();
			}}
		>
			<label class="flex flex-col gap-1 text-sm">
				<span>New name</span>
				<Input bind:value={to} autocomplete="off" maxlength={60} />
			</label>
			<p class="text-xs text-muted-foreground" data-testid="rename-stays">
				Links and Claude go on using its identifier,
				<span class="font-mono text-foreground">{ws}</span>.
			</p>
			{#if error}<p class="text-sm text-destructive" role="alert">{sentence(error)}</p>{/if}
			<Dialog.Footer class="sm:items-center">
				{#if blocked}<span class="order-last mr-auto text-xs text-muted-foreground sm:order-none"
						>{blocked}</span
					>{/if}
				<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
				<Button type="submit" disabled={!!blocked || busy} {...workspaces.off}>Rename</Button>
			</Dialog.Footer>
		</form>
	</Dialog.Content>
</Dialog.Root>
