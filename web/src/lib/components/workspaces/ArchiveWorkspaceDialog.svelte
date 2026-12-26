<script lang="ts">
	// Archiving a workspace: out of every list, search and start, with
	// everything kept. Its name is typed, and no session may work in it.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Unauthorized } from '#lib/api/client.js';
	import { archiveWorkspace, fetchWorkspaceDetail } from '#lib/api/index.js';
	import type { WorkspaceDetail } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projects } from '#lib/projects.svelte.js';
	import { sentence } from '#lib/workspace-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';
	import LiveSessions from './LiveSessions.svelte';
	import Stakes from './Stakes.svelte';

	let { open = $bindable(false), ws }: { open?: boolean; ws: string } = $props();

	const name = $derived(live.wsName(ws));
	let view = $state<WorkspaceDetail | null>(null);
	let loadError = $state('');
	let typed = $state('');
	let busy = $state(false);
	let error = $state('');

	$effect(() => {
		if (!open) return;
		view = null;
		loadError = '';
		typed = '';
		error = '';
		fetchWorkspaceDetail(ws)
			.then((v) => (view = v))
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else loadError = (e as Error).message;
			});
	});

	const blocked = $derived(
		!view
			? 'Looking at the workspace…'
			: view.live.length
				? 'Stop the sessions in it first.'
				: typed.trim() !== ws
					? `Type ${ws} to archive it.`
					: ''
	);

	async function archive() {
		if (blocked || busy) return;
		busy = true;
		error = '';
		try {
			await archiveWorkspace(ws, typed.trim());
			open = false;
			void workspaces.load();
			void projects.reload();
			if (page.params.ws === ws) await goto('/projects');
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content
		class="flex max-h-[min(92dvh,52rem)] flex-col gap-4 overflow-y-auto sm:max-w-lg"
		data-testid="archive-workspace"
	>
		<Dialog.Header>
			<Dialog.Title>Archive {name}</Dialog.Title>
			<Dialog.Description>
				It leaves every list and search. Everything in it is kept, and you can restore it on the
				Workspaces page at any time.
			</Dialog.Description>
		</Dialog.Header>
		{#if loadError}
			<p class="text-sm text-destructive" role="alert">{loadError}</p>
		{:else if !view}
			<p class="text-sm text-muted-foreground">Looking at the workspace…</p>
		{:else}
			<LiveSessions sessions={view.live} {ws} />
			<Stakes {view} />
			<ul class="flex list-disc flex-col gap-0.5 pl-5 text-sm">
				<li>Sessions started in its directory get no notes from ccdash and can write none.</li>
				<li>Its directories stay on your machines.</li>
			</ul>
			<form
				class="flex flex-col gap-4"
				onsubmit={(e) => {
					e.preventDefault();
					void archive();
				}}
			>
				<label class="flex flex-col gap-1 text-sm">
					<span>Type <span class="font-mono font-medium">{ws}</span> to archive it</span>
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
						{...workspaces.off}>Archive {name}</Button
					>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>
