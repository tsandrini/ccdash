<script lang="ts">
	// What a session's actions ask, once for the whole panel, so that a
	// dialog stays when the row it was opened from goes: the question before
	// one that asks first (`lib/session-acts.svelte.ts`), and the new name
	// (`lib/renamer.svelte.ts`).
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { renamer } from '#lib/renamer.svelte.js';
	import { acts } from '#lib/session-acts.svelte.js';
	import { label } from '#lib/session.js';

	const asked = $derived(acts.asked);
	// NOTE: as it is now, not as it was when it was asked: it may have begun to work
	const about = $derived(asked && (live.sessions.get(asked.session.id) ?? asked.session));
	const prompt = $derived(about ? (asked?.action.confirm?.(about) ?? null) : null);

	let name = $state('');
	const now = $derived(renamer.ask ? label(renamer.ask.session) : '');
	$effect(() => {
		if (renamer.ask) name = label(renamer.ask.session);
	});
	const usable = $derived(Boolean(name.trim()) && name.trim() !== now);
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

<Dialog.Root bind:open={renamer.open}>
	<Dialog.Content data-testid="session-rename">
		<Dialog.Header>
			<Dialog.Title>Rename the session</Dialog.Title>
			<Dialog.Description>
				The name shows here at once; Claude Code takes it over at the session's next prompt.
			</Dialog.Description>
		</Dialog.Header>
		<form
			class="flex flex-col gap-3"
			onsubmit={(e) => {
				e.preventDefault();
				if (usable) void renamer.rename(name.trim());
			}}
		>
			<Input
				bind:value={name}
				maxlength={100}
				autocomplete="off"
				aria-label="New name"
				onfocus={(e: FocusEvent) => (e.currentTarget as HTMLInputElement).select()}
			/>
			{#if renamer.error}<p class="text-sm text-critical" role="alert">{renamer.error}</p>{/if}
			<Dialog.Footer>
				<Button variant="outline" type="button" onclick={() => (renamer.open = false)}
					>Cancel</Button
				>
				<Button type="submit" disabled={renamer.busy || !usable} needs="sessions:manage"
					>Rename</Button
				>
			</Dialog.Footer>
		</form>
	</Dialog.Content>
</Dialog.Root>
