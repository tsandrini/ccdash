<script lang="ts">
	// Restoring a removed project: it is a project again, with the notes its
	// removal archived or without. What was moved or deleted then does not
	// come back; when no machine has its directory any more, one can make
	// it anew.
	import { goto } from '$app/navigation';
	import { Unauthorized } from '#lib/api/client.js';
	import { checkProject, restoreProject } from '#lib/api/index.js';
	import type { Tombstone } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';
	import { makerOf } from '#lib/project-machines.js';
	import { removedOn } from '#lib/project-registry.js';
	import { projects } from '#lib/projects.svelte.js';

	let {
		open = $bindable(false),
		ws,
		stone
	}: {
		open?: boolean;
		ws: string;
		/** The removed project; null while none is picked. */
		stone: Tombstone | null;
	} = $props();

	/** Leaves the project without a directory. */
	const NOWHERE = '';

	let withNotes = $state(true);
	/** The connected machines of the workspace, and those that have its directory. */
	let machines = $state<string[] | null>(null);
	let holders = $state<string[]>([]);
	let makeOn = $state(NOWHERE);
	let busy = $state(false);
	let error = $state('');

	$effect(() => {
		if (!open || !stone) return;
		const name = stone.name;
		withNotes = true;
		machines = null;
		holders = [];
		makeOn = NOWHERE;
		error = '';
		checkProject(ws, name)
			.then((found) => {
				holders = found.machines.filter((m) => m.state === 'there').map((m) => m.host);
				machines = found.machines
					.filter((m) => m.state === 'not_there' && !m.problem)
					.map((m) => m.host);
				if (!holders.length) makeOn = makerOf(found.machines, live.here);
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				// NOTE: the restore itself needs no machine: it goes on without the directory's part
				machines = [];
			});
	});

	const places = $derived([
		...(machines ?? []).map((h) => ({ value: h, label: `A new one on ${h}` })),
		{ value: NOWHERE, label: 'None', hint: 'the project comes back without a directory' }
	]);

	async function restore() {
		if (!stone) return;
		busy = true;
		error = '';
		try {
			await restoreProject(ws, stone.name, {
				notes: withNotes && stone.notes > 0,
				host: !holders.length && makeOn ? makeOn : undefined
			});
			open = false;
			void projects.reload();
			await goto(projectHref(ws, stone.name));
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="sm:max-w-lg" data-testid="restore-project">
		{#if stone}
			<Dialog.Header>
				<Dialog.Title>Restore {stone.name}</Dialog.Title>
				<Dialog.Description>
					Removed on {removedOn(stone.removed_at, live.now)}. Restored, it is a project of {live.wsName(
						ws
					)} again: sessions start in it and file their notes under it. What its removal moved to another
					project or deleted does not come back.
				</Dialog.Description>
			</Dialog.Header>
			<form
				class="flex flex-col gap-3"
				onsubmit={(e) => {
					e.preventDefault();
					void restore();
				}}
			>
				{#if stone.notes}
					<label class="flex items-start gap-2 text-sm">
						<Switch bind:checked={withNotes} aria-label="With its notes" class="mt-0.5" />
						<span class="flex flex-col gap-0.5">
							<span class="font-medium">With its notes</span>
							<span class="text-xs text-muted-foreground">
								The {plural(stone.notes, 'note')} archived at its removal become active again, as far
								as they are still archived. Off: they stay archived.
							</span>
						</span>
					</label>
				{:else}
					<p class="text-sm text-muted-foreground">No note was archived at its removal.</p>
				{/if}
				<div class="flex flex-col gap-1 text-sm" data-testid="restore-directory">
					<span class="font-medium">Directory</span>
					{#if machines === null}
						<span class="text-xs text-muted-foreground">Looking at the machines…</span>
					{:else if holders.length}
						<span class="text-xs text-muted-foreground">
							Still on {holders.join(', ')}: nothing is made.
						</span>
					{:else if machines.length}
						<SmartSelect label="Directory" bind:value={makeOn} options={places} />
						<span class="text-xs text-muted-foreground">
							No connected machine has its directory any more. A new one is empty, with a git
							repository (<code class="font-mono">git init</code>).
						</span>
					{:else}
						<span class="text-xs text-muted-foreground">
							No machine of {live.wsName(ws)} is connected: the project comes back without a directory.
						</span>
					{/if}
				</div>
				{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
				<Dialog.Footer>
					<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
					<Button type="submit" disabled={busy || machines === null} needs="projects:manage"
						>Restore</Button
					>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>
