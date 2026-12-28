<script lang="ts">
	// The sessions: on a phone the list the pane has on a larger screen;
	// beside the pane there is nothing to add to it yet.
	import Blank from '#lib/components/app/Blank.svelte';
	import SideList from '#lib/components/shell/side/SideList.svelte';
	import { shell } from '#lib/shell.svelte.js';
</script>

{#if shell.phone}
	<div class="@container/pane flex h-full flex-col bg-sidebar pt-1.5 text-sidebar-foreground">
		<SideList page />
	</div>
{:else}
	<Blank>Pick a session in the list, or start one with the plus.</Blank>
{/if}
