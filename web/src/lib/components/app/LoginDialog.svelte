<script lang="ts">
	// Asks for the access token when none is stored or the hub rejected it.
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { refusedDevKey, setToken, token, tokenFrom } from '#lib/api/client.js';
	import { live } from '#lib/live/store.svelte.js';
	import { pwa } from '#lib/pwa.svelte.js';

	let value = $state('');
	const rejected = $derived(live.needToken && Boolean(token()));
	/** The dev server signs this machine's requests with a key the hub
	 * refused: a token typed here would be replaced by it all the same. */
	const devKey = $derived(live.needToken && refusedDevKey());

	function submit(event: SubmitEvent) {
		event.preventDefault();
		const t = tokenFrom(value);
		if (!t) return;
		setToken(t);
		value = '';
		live.run();
		pwa.syncSubscription();
	}
</script>

<Dialog.Root open={live.needToken} onOpenChange={() => {}}>
	<Dialog.Content
		showCloseButton={false}
		interactOutsideBehavior="ignore"
		escapeKeydownBehavior="ignore"
	>
		{#if devKey}
			<Dialog.Header>
				<Dialog.Title>The dev server's key was refused</Dialog.Title>
				<Dialog.Description>
					This dev server signs this machine's requests with its key (<code class="font-mono"
						>CCDASH_KEY</code
					>), and the hub did not accept it: it is revoked, has expired, or is another hub's. Make
					one under Settings › Devices on the hub and start the server again with it (<code
						class="font-mono">just live restart real</code
					>).
				</Dialog.Description>
			</Dialog.Header>
			<Dialog.Footer>
				<Button onclick={() => live.run()}>Try again</Button>
			</Dialog.Footer>
		{:else}
			<Dialog.Header>
				<img src="/icon.svg" alt="ccdash" width="40" height="40" class="mb-1" />
				<Dialog.Title>Sign in to ccdash</Dialog.Title>
				<Dialog.Description>
					Run <code class="font-mono">ccdash url --hub --qr</code> on the hub and scan the code, or paste
					the token or the printed link here.
				</Dialog.Description>
			</Dialog.Header>
			<form class="flex flex-col gap-3" onsubmit={submit}>
				{#if rejected}
					<p class="text-sm text-critical" role="alert">That token was not accepted.</p>
				{/if}
				<Input bind:value autocomplete="off" spellcheck={false} required aria-label="Token" />
				<Dialog.Footer>
					<Button type="submit">Connect</Button>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>
