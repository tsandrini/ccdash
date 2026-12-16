<script lang="ts">
	// "Renew" of a key's row in Settings › Devices: a new life, counted
	// from now. Also for a key past its expiry, while the hub keeps it.
	import { untrack } from 'svelte';
	import { Unauthorized } from '#lib/api/client.js';
	import { renewToken, type Token } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { KEY_LIVES } from '#lib/permissions.js';

	let {
		token,
		onclose,
		onsaved
	}: {
		/** The key that is renewed; null while the dialog is closed. */
		token: Token | null;
		/** The dialog was closed. */
		onclose: () => void;
		/** The key was renewed: the list is read again. */
		onsaved: () => void | Promise<void>;
	} = $props();

	/** The key last shown: its name stays in the heading while the dialog closes. */
	let shown = $state<Token | null>(null);
	let days = $state('30');
	let busy = $state(false);
	let error = $state('');

	$effect(() => {
		if (!token) return;
		const opened = token;
		untrack(() => {
			shown = opened;
			days = '30';
			busy = false;
			error = '';
		});
	});

	async function renew() {
		if (!shown || busy) return;
		busy = true;
		error = '';
		try {
			await renewToken(shown.id, Number(days));
			await onsaved();
			onclose();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog.Root
	bind:open={
		() => token !== null,
		(open) => {
			if (!open) onclose();
		}
	}
>
	<Dialog.Content data-testid="token-renew">
		<Dialog.Header>
			<Dialog.Title>Renew {shown?.label ?? ''}?</Dialog.Title>
			<Dialog.Description>
				{#if shown?.ended}
					It has ended and works again once renewed, with the secret it has.
				{:else}
					Its life is counted anew from now; its secret stays the same.
				{/if}
				What it may do does not change.
			</Dialog.Description>
		</Dialog.Header>
		<label class="flex flex-col gap-1 text-sm font-medium">
			It lives
			<SmartSelect
				bind:value={days}
				options={KEY_LIVES.map((l) => ({ value: String(l.days), label: l.label }))}
				label="How long the key lives from now"
				disabled={busy}
			/>
		</label>
		{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
		<Dialog.Footer>
			<Button variant="outline" onclick={onclose}>Cancel</Button>
			<Button disabled={busy} needs="devices:manage" data-testid="renew-save" onclick={renew}
				>Renew</Button
			>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
