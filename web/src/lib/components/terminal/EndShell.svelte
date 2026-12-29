<script lang="ts">
	// Asks before a shell is ended (`lib/shell-menu.svelte.ts`).
	import { Unauthorized } from '#lib/api/client.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { ender, endShell, type ShellRef } from '#lib/shell-menu.svelte.js';
	import { told } from '#lib/told.svelte.js';

	const shell = $derived(ender.shell);

	async function end(shell: ShellRef) {
		ender.open = false;
		try {
			await endShell(shell);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else told.say(`${shell.name}: ${(e as Error).message}`, true);
		}
	}
</script>

<Dialog.Root bind:open={ender.open}>
	<Dialog.Content data-testid="end-shell">
		{#if shell}
			<Dialog.Header>
				<Dialog.Title>End “{shell.name}” on {shell.host}?</Dialog.Title>
				<Dialog.Description>
					The shell ends with everything running in it{shell.command ? ` (${shell.command})` : ''}.
					Closing the page or the pane instead leaves it running.
				</Dialog.Description>
			</Dialog.Header>
			<Dialog.Footer>
				<Button variant="outline" onclick={() => (ender.open = false)}>Cancel</Button>
				<Button variant="destructive" needs="shells:use" onclick={() => end(shell)}>End it</Button>
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
