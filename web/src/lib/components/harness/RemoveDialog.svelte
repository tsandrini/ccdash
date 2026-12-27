<script lang="ts">
	// Asks before several entries are removed at once, and removes them:
	// all or none. It names each one, since a ticked row may stand on
	// another page of the table.
	import { Unauthorized } from '#lib/api/client.js';
	import { removeHarnessAll } from '#lib/api/index.js';
	import type { HarnessEntry } from '#lib/api/types.js';
	import SheetDialog from '#lib/components/app/SheetDialog.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { plural } from '#lib/format.js';
	import { placeOf, refusalText } from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';

	let {
		entries,
		onclose,
		ondone
	}: {
		/** The entries to remove; null while the dialog is closed. */
		entries: HarnessEntry[] | null;
		onclose: () => void;
		/** They are removed: the lists follow by the stream. */
		ondone?: () => void;
	} = $props();

	let busy = $state(false);
	let error = $state('');
	const shown = $derived(entries !== null);
	/** Kept while the dialog closes. */
	let listed = $state.raw<HarnessEntry[]>([]);
	$effect(() => {
		if (!entries) return;
		listed = entries;
		error = '';
	});

	async function remove() {
		if (busy || !listed.length) return;
		busy = true;
		error = '';
		try {
			await removeHarnessAll(listed.map((entry) => entry.id));
			ondone?.();
			onclose();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = refusalText(e);
		} finally {
			busy = false;
		}
	}
</script>

<SheetDialog
	title="Remove {plural(listed.length, 'entry', 'entries')}?"
	data-testid="harness-remove-all-dialog"
	bind:open={
		() => shown,
		(open) => {
			if (!open) onclose();
		}
	}
>
	{#snippet description()}
		Their files are taken off the machines, but for a copy that was changed there, which stays.
		Their versions and their history stay here, and publishing a draft brings one back.
	{/snippet}

	<ul class="flex flex-col gap-1">
		{#each listed as entry (entry.id)}
			<li class="flex min-w-0 flex-col" data-testid="harness-remove-all-entry">
				<span class="font-mono text-sm">{entry.name}</span>
				<span class="truncate font-mono text-[11px] text-muted-foreground">{placeOf(entry)}</span>
			</li>
		{/each}
	</ul>

	{#snippet notice()}
		{#if error}
			<p class="py-2 text-sm text-destructive" role="alert">{error}</p>
		{/if}
	{/snippet}

	{#snippet footer()}
		<Button variant="ghost" onclick={onclose}>Cancel</Button>
		<Button
			variant="destructive"
			disabled={busy}
			needs="harness:publish"
			data-testid="harness-remove-all-confirm"
			onclick={remove}>Remove {listed.length}</Button
		>
	{/snippet}
</SheetDialog>
