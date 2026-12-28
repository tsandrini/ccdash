<script lang="ts">
	// The dialogs about a workspace, once for the whole panel: a deletion
	// says what is left to clean up after the workspace's page is gone. And
	// the list they are about, read again whenever the hub says that a
	// workspace, or how it stands on a machine, is otherwise.
	import { untrack } from 'svelte';
	import { access } from '#lib/access.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { workspaces, type WorkspaceAsk } from '#lib/workspaces.svelte.js';
	import ArchiveWorkspaceDialog from './ArchiveWorkspaceDialog.svelte';
	import DirectoryDialog from './DirectoryDialog.svelte';
	import DeleteWorkspaceDialog from './DeleteWorkspaceDialog.svelte';
	import MachineDialog from './MachineDialog.svelte';
	import RenameWorkspaceDialog from './RenameWorkspaceDialog.svelte';
	import RestoreWorkspaceDialog from './RestoreWorkspaceDialog.svelte';

	$effect(() => {
		void live.workspacesTold;
		void live.workspaces;
		// NOTE: `me` may come after the snapshot, and says whether they are to be read
		if (live.ready && access.me) untrack(() => void workspaces.load());
	});

	const ws = $derived(workspaces.asked.ws);
	const is = (what: WorkspaceAsk) => workspaces.asked.what === what;
	function set(what: WorkspaceAsk, on: boolean) {
		if (on) workspaces.asked = { ...workspaces.asked, what };
		else if (is(what)) workspaces.asked = { ...workspaces.asked, what: null };
	}
</script>

<RenameWorkspaceDialog bind:open={() => is('rename'), (on) => set('rename', on)} {ws} />
<DirectoryDialog
	bind:open={() => is('directory'), (on) => set('directory', on)}
	{ws}
	host={workspaces.asked.host}
/>
<MachineDialog
	bind:open={() => is('machine'), (on) => set('machine', on)}
	{ws}
	host={workspaces.asked.host}
	act={workspaces.asked.act}
/>
<RestoreWorkspaceDialog bind:open={() => is('restore'), (on) => set('restore', on)} {ws} />
<ArchiveWorkspaceDialog bind:open={() => is('archive'), (on) => set('archive', on)} {ws} />
<DeleteWorkspaceDialog bind:open={() => is('delete'), (on) => set('delete', on)} {ws} />
