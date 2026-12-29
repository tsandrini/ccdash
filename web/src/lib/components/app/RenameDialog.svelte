<script lang="ts">
	// The one form for another name (`lib/renamer.svelte.ts`), mounted once
	// in the shell: the old name is picked, Enter takes the new one.
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { renamer } from '#lib/renamer.svelte.js';

	const asked = $derived(renamer.asked);
	let name = $state('');
	$effect(() => {
		if (asked) name = asked.now;
	});
	// NOTE: the old name is good, too: it may only stand for one ("bash · web")
	const usable = $derived(Boolean(name.trim()));
	/** What the name was picked for: once each time, not when a terminal
	 * behind the form takes the focus and it comes back. */
	let picked: typeof asked = null;
</script>

<Dialog.Root bind:open={renamer.open}>
	<Dialog.Content data-testid="rename">
		{#if asked}
			<Dialog.Header>
				<Dialog.Title>{asked.title}</Dialog.Title>
				<Dialog.Description>{asked.hint}</Dialog.Description>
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
					maxlength={asked.max}
					autocomplete="off"
					aria-label="New name"
					onfocus={(e: FocusEvent) => {
						if (picked === asked) return;
						picked = asked;
						(e.currentTarget as HTMLInputElement).select();
					}}
				/>
				{#if renamer.error}<p class="text-sm text-critical" role="alert">{renamer.error}</p>{/if}
				<Dialog.Footer>
					<Button variant="outline" type="button" onclick={() => (renamer.open = false)}
						>Cancel</Button
					>
					<Button type="submit" disabled={renamer.busy || !usable} needs={asked.needs}
						>Rename</Button
					>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>
