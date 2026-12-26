<script lang="ts">
	// What a token of Settings › Devices may do and sees, to read: opened
	// from the grant on its row. Changing it is the row's "Change what it
	// may do".
	import { untrack } from 'svelte';
	import { live } from '#lib/live/store.svelte.js';
	import type { Token } from '#lib/api/index.js';
	import SheetDialog from '#lib/components/app/SheetDialog.svelte';
	import PermissionList from '#lib/components/permissions/PermissionList.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { plural } from '#lib/format.js';
	import { access } from '#lib/access.svelte.js';
	import { PERMISSIONS, PRESETS } from '#lib/permissions.js';
	import { seesTitle } from '#lib/permissions/sight.js';

	let {
		token,
		onclose
	}: {
		/** The token whose grant is listed; null while the dialog is closed. */
		token: Token | null;
		/** The dialog was closed. */
		onclose: () => void;
	} = $props();

	/** The token last shown: it stays on the screen while the dialog closes. */
	let shown = $state<Token | null>(null);
	$effect(() => {
		if (!token) return;
		const opened = token;
		untrack(() => (shown = opened));
	});

	const held = $derived(new Set(shown?.codes));
	const permissions = $derived(PERMISSIONS.filter((p) => held.has(p.code)));
	const preset = $derived(PRESETS.find((p) => p.name === shown?.preset));
</script>

<SheetDialog
	title="What {shown?.label ?? 'it'} may do"
	data-testid="token-grant-list"
	tall
	bind:open={
		() => token !== null,
		(open) => {
			if (!open) onclose();
		}
	}
>
	{#snippet description()}
		{#if preset}
			The preset {preset.label}: {plural(permissions.length, 'permission')} now, and what is added to
			the preset later.
		{:else}
			A set of its own: {plural(permissions.length, 'permission')}, as picked.
		{/if}
		{#if shown}<span data-testid="grant-list-sees"
				>{seesTitle({ ...shown, workspaces: live.wsNames(shown.workspaces) }, access.who)}.</span
			>{/if}
	{/snippet}

	<PermissionList {permissions} emptyText="It holds no permission." />

	{#snippet footer()}
		<Button variant="outline" onclick={onclose}>Close</Button>
	{/snippet}
</SheetDialog>
