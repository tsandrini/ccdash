<script lang="ts">
	// The question before a session's action that asks first
	// (`lib/session-acts.svelte.ts`), once for the whole panel, so that it
	// stays when the row it was opened from goes.
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { acts } from '#lib/session-acts.svelte.js';

	const asked = $derived(acts.asked);
	// NOTE: as it is now, not as it was when it was asked: it may have begun to work
	const about = $derived(asked && (live.sessions.get(asked.session.id) ?? asked.session));
	const prompt = $derived(about ? (asked?.action.confirm?.(about) ?? null) : null);
</script>

<Dialog.Root bind:open={acts.asking}>
	<Dialog.Content data-testid="session-confirm">
		{#if asked && prompt}
			<Dialog.Header>
				<Dialog.Title>{prompt.title}</Dialog.Title>
				<Dialog.Description>{prompt.body}</Dialog.Description>
			</Dialog.Header>
			{#if acts.error}<p class="text-sm text-critical" role="alert">{acts.error}</p>{/if}
			<Dialog.Footer>
				<Button variant="outline" onclick={() => (acts.asking = false)}>Cancel</Button>
				<Button
					variant={asked.action.destructive || asked.action.id === 'forget'
						? 'destructive'
						: 'default'}
					disabled={acts.busy(asked.session.id)}
					needs={asked.action.needs}
					onclick={() => acts.run()}>{prompt.button}</Button
				>
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
