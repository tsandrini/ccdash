<script lang="ts">
	// Deleting a workspace, with everything it takes in figures, a copy of
	// the notes to keep first, and the directories it leaves on the machines
	// for the owner to clean up, before and after. Nothing happens until its
	// name is typed; a session working in it stops it.
	import DownloadIcon from '@lucide/svelte/icons/download';
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Unauthorized } from '#lib/api/client.js';
	import { deleteWorkspace, fetchWorkspaceDetail, workspaceNotes } from '#lib/api/index.js';
	import type { DeletedWorkspace, WorkspaceDetail } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { fmtBytes, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projects } from '#lib/projects.svelte.js';
	import { sentence } from '#lib/workspace-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';
	import Leftovers from './Leftovers.svelte';
	import LiveSessions from './LiveSessions.svelte';
	import Stakes from './Stakes.svelte';

	let { open = $bindable(false), ws }: { open?: boolean; ws: string } = $props();

	/** Kept as it was: after the deletion nothing says it any more. */
	let name = $state('');
	let view = $state<WorkspaceDetail | null>(null);
	let loadError = $state('');
	let unsync = $state(true);
	let typed = $state('');
	let busy = $state(false);
	let saving = $state(false);
	let error = $state('');
	let done = $state<DeletedWorkspace | null>(null);

	$effect(() => {
		if (!open) return;
		name = untrack(() => workspaces.get(ws)?.name ?? live.wsName(ws));
		view = null;
		loadError = '';
		unsync = true;
		typed = '';
		error = '';
		done = null;
		fetchWorkspaceDetail(ws)
			.then((v) => (view = v))
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else loadError = (e as Error).message;
			});
	});

	const notes = $derived(Object.values(view?.stakes.notes ?? {}).reduce((a, b) => a + b, 0));
	const blocked = $derived(
		!view
			? 'Asking the machines…'
			: view.live.length
				? 'Stop the sessions in it first.'
				: typed.trim() !== ws
					? `Type ${ws} to delete it.`
					: ''
	);

	async function save() {
		saving = true;
		error = '';
		try {
			const blob = await workspaceNotes(ws);
			const a = document.createElement('a');
			a.href = URL.createObjectURL(blob);
			a.download = `${ws}-notes.zip`;
			a.click();
			URL.revokeObjectURL(a.href);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			saving = false;
		}
	}

	async function remove() {
		if (blocked || busy) return;
		busy = true;
		error = '';
		try {
			done = await deleteWorkspace(ws, {
				confirm: typed.trim(),
				unsync: view?.carried ? unsync : false
			});
			void workspaces.load();
			void projects.reload();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	function close() {
		open = false;
		if (page.params.ws === ws) void goto('/workspaces');
	}
</script>

<Dialog.Root bind:open={() => open, (on) => (on ? (open = true) : done ? close() : (open = false))}>
	<Dialog.Content
		class="flex max-h-[min(92dvh,56rem)] w-[min(96vw,40rem)] flex-col gap-4 overflow-y-auto sm:max-w-none"
		data-testid="delete-workspace"
	>
		<Dialog.Header>
			<Dialog.Title>{done ? `${name} is deleted` : `Delete ${name}`}</Dialog.Title>
			<Dialog.Description>
				{#if done}
					Everything ccdash kept of it is gone{done.units
						? `, and the workspace sync no longer carries its ${plural(done.units, 'repository', 'repositories')}`
						: ''}.
				{:else}
					Everything ccdash keeps of it goes for good and cannot be brought back.
				{/if}
			</Dialog.Description>
		</Dialog.Header>

		{#if done}
			<Leftovers machines={done.left} done />
			<Dialog.Footer>
				<Button onclick={close}>Done</Button>
			</Dialog.Footer>
		{:else if loadError}
			<p class="text-sm text-destructive" role="alert">{loadError}</p>
		{:else if !view}
			<p class="text-sm text-muted-foreground">Asking the machines what they have of {name}…</p>
		{:else}
			<LiveSessions sessions={view.live} {ws} />

			<section class="flex flex-col gap-2">
				<h3 class="text-sm font-semibold">Deleted for good</h3>
				<Stakes {view} tone="loss" />
				{#if view.stakes.tokens.length}
					<p class="text-xs text-muted-foreground">
						Keys and devices that see only some workspaces lose it: {view.stakes.tokens.join(', ')}.
					</p>
				{/if}
				<div class="flex flex-wrap items-center gap-2">
					<Button variant="outline" size="sm" disabled={!notes || saving} onclick={save}>
						<DownloadIcon /> Save the notes first (.zip)
					</Button>
					{#if workspaces.get(ws)?.archived_at === null}
						<Button variant="ghost" size="sm" onclick={() => workspaces.ask('archive', ws)}
							>Archive it instead</Button
						>
					{/if}
				</div>
			</section>

			<Leftovers machines={view.machines.filter((m) => m.state === 'in_use')} />

			{#if view.carried}
				<label class="flex items-start gap-2 text-sm">
					<Switch bind:checked={unsync} aria-label="Stop syncing it" class="mt-0.5" />
					<span class="flex flex-col gap-0.5">
						<span class="font-medium">Stop syncing it</span>
						<span class="text-xs text-muted-foreground">
							The workspace sync carries {plural(view.carried.units, 'directory', 'directories')} of it
							({fmtBytes(view.carried.bytes)}).
							{unsync
								? "The hub's copies are deleted; each machine keeps its own."
								: 'It goes on, and what you delete on one machine is deleted on the others.'}
						</span>
					</span>
				</label>
			{/if}

			{#if view.stakes.sessions}
				<p class="text-xs text-muted-foreground">
					The history of its {plural(view.stakes.sessions, 'past session')} stays, in no workspace.
				</p>
			{/if}

			<form
				class="flex flex-col gap-4"
				onsubmit={(e) => {
					e.preventDefault();
					void remove();
				}}
			>
				<label class="flex flex-col gap-1 text-sm">
					<span>Type <span class="font-mono font-medium">{ws}</span> to delete it</span>
					<Input bind:value={typed} autocomplete="off" autocapitalize="off" spellcheck={false} />
				</label>
				{#if error}<p class="text-sm text-destructive" role="alert">{sentence(error)}</p>{/if}
				<Dialog.Footer class="sm:items-center">
					{#if blocked}<span class="order-last mr-auto text-xs text-muted-foreground sm:order-none"
							>{blocked}</span
						>{/if}
					<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
					<Button
						type="submit"
						variant="destructive"
						disabled={!!blocked || busy}
						{...workspaces.off}>Delete {name}</Button
					>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>
