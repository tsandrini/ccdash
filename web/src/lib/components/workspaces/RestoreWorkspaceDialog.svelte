<script lang="ts">
	// Restoring an archived workspace: everything in it comes back at once,
	// so it is confirmed as archiving it was.
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchWorkspaceDetail, restoreWorkspace } from '#lib/api/index.js';
	import type { WorkspaceDetail } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projects } from '#lib/projects.svelte.js';
	import { sentence } from '#lib/workspace-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';
	import Stakes from './Stakes.svelte';

	let { open = $bindable(false), ws }: { open?: boolean; ws: string } = $props();

	const name = $derived(workspaces.get(ws)?.name ?? live.wsName(ws));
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
		!view ? 'Looking at the workspace…' : typed.trim() !== ws ? `Type ${ws} to restore it.` : ''
	);

	async function restore() {
		if (blocked || busy) return;
		busy = true;
		error = '';
		try {
			await restoreWorkspace(ws, typed.trim());
			open = false;
			void workspaces.load();
			void projects.reload();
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
		data-testid="restore-workspace"
	>
		<Dialog.Header>
			<Dialog.Title>Restore {name}</Dialog.Title>
			<Dialog.Description>
				It comes back to every list and search, with everything that was in it.
			</Dialog.Description>
		</Dialog.Header>
		{#if loadError}
			<p class="text-sm text-destructive" role="alert">{loadError}</p>
		{:else if !view}
			<p class="text-sm text-muted-foreground">Looking at the workspace…</p>
		{:else}
			<Stakes {view} />
			<ul class="flex list-disc flex-col gap-0.5 pl-5 text-sm">
				<li>Sessions in its directories get its notes again and write into them.</li>
				<li>ccdash keeps its instructions and skills in its directories up to date again.</li>
				<li>Your machines are looked at again: a directory that is gone is listed as missing.</li>
			</ul>
			<form
				class="flex flex-col gap-4"
				onsubmit={(e) => {
					e.preventDefault();
					void restore();
				}}
			>
				<label class="flex flex-col gap-1 text-sm">
					<span>Type <span class="font-mono font-medium">{ws}</span> to restore it</span>
					<Input bind:value={typed} autocomplete="off" autocapitalize="off" spellcheck={false} />
				</label>
				{#if error}<p class="text-sm text-destructive" role="alert">{sentence(error)}</p>{/if}
				<Dialog.Footer class="sm:items-center">
					{#if blocked}<span class="order-last mr-auto text-xs text-muted-foreground sm:order-none"
							>{blocked}</span
						>{/if}
					<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
					<Button type="submit" disabled={!!blocked || busy} {...workspaces.off}
						>Restore {name}</Button
					>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>
