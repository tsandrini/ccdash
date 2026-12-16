<script lang="ts">
	// "Change what it may do" of a token's row in Settings › Devices: the
	// grant as it is saved, the picker over it with the `+N −M` marks, and
	// Save once something differs. Lowering this device's own token is
	// said before it is saved: from here it cannot be taken back.
	import { untrack } from 'svelte';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { regrantToken, type Token } from '#lib/api/index.js';
	import SheetDialog from '#lib/components/app/SheetDialog.svelte';
	import GrantField from '#lib/components/permissions/GrantField.svelte';
	import SelectionDiff from '#lib/components/permissions/SelectionDiff.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import {
		grantBody,
		grantOf,
		grantProblem,
		OWN_SET,
		sameGrant,
		taken,
		type Grant
	} from '#lib/permissions/grant.js';
	import { selectionDiff } from '#lib/permissions/groups.js';

	let {
		token,
		onclose,
		onsaved
	}: {
		/** The token whose grant is changed; null while the dialog is closed. */
		token: Token | null;
		/** The dialog was closed. */
		onclose: () => void;
		/** The grant was saved: the list is read again. */
		onsaved: () => void | Promise<void>;
	} = $props();

	/** The token last shown: its name stays in the heading while the dialog closes. */
	let shown = $state<Token | null>(null);
	let saved = $state<Grant>({ choice: OWN_SET, codes: [] });
	let grant = $state<Grant>({ choice: OWN_SET, codes: [] });
	let busy = $state(false);
	let error = $state('');

	$effect(() => {
		if (!token) return;
		const opened = token;
		// NOTE: untracked: the grant being edited is written here, not read
		untrack(() => {
			shown = opened;
			saved = grantOf(opened);
			grant = grantOf(opened);
			busy = false;
			error = '';
		});
	});

	const what = $derived(shown?.kind === 'key' ? 'key' : 'device');
	const problem = $derived(grantProblem(grant));
	const changed = $derived(!sameGrant(grant, saved));
	const diff = $derived(
		selectionDiff(
			[...saved.codes, ...taken(grant.codes, saved.codes)],
			new Set(saved.codes),
			new Set(grant.codes)
		)
	);
	/** What this device's own token would give up. */
	const lost = $derived(shown?.current ? taken(saved.codes, grant.codes) : []);

	async function save() {
		if (!shown || busy || problem || !changed) return;
		busy = true;
		error = '';
		try {
			await regrantToken(shown.id, grantBody(grant));
			// NOTE: its own grant: what this device may do is asked anew, before the list is
			if (shown.current) await access.load();
			await onsaved();
			onclose();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<SheetDialog
	title="What {shown?.label ?? 'it'} may do"
	data-testid="token-grant"
	tall
	bind:open={
		() => token !== null,
		(open) => {
			if (!open) onclose();
		}
	}
>
	{#snippet description()}
		{#if shown?.current}
			The token this {what} itself uses. What it gives up here it cannot take back: a token hands out
			only what it holds.
		{:else}
			It takes effect at once: a live view the {what} holds open is ended and comes back with the new
			grant.
		{/if}
	{/snippet}

	<GrantField bind:grant {saved} disabled={busy} />

	{#snippet notice()}
		{#if lost.length}
			<p
				class="my-2 rounded-md border border-critical/40 bg-critical/10 px-3 py-2 text-sm"
				role="alert"
				data-testid="grant-own-warning"
			>
				This lowers what this {what} itself may do, by {plural(lost.length, 'permission')}, and it
				cannot be undone from here: a token hands out only what it holds.
				{#if lost.includes('devices:manage')}
					Without <code class="font-mono">devices:manage</code> it changes no token any more, its own
					included: another device that may has to give it back.
				{/if}
			</p>
		{:else if changed && !diff}
			<p class="py-2 text-xs text-muted-foreground">
				The same permissions, {grant.choice === OWN_SET
					? 'kept as a set of its own: it no longer follows the preset.'
					: 'held as the preset: it follows the catalogue from now on.'}
			</p>
		{/if}
		{#if error}
			<p class="py-2 text-sm text-destructive" role="alert">{error}</p>
		{:else if problem}
			<p class="py-2 text-xs text-muted-foreground">{problem}.</p>
		{/if}
	{/snippet}

	{#snippet footer()}
		{#if diff}
			<span
				class="me-auto flex items-center gap-2 text-xs text-muted-foreground max-sm:justify-center"
			>
				Not saved yet: <SelectionDiff {diff} />
			</span>
		{/if}
		<Button variant="outline" onclick={onclose}>Cancel</Button>
		<Button
			variant={lost.length ? 'destructive' : 'default'}
			disabled={busy || !changed || problem !== undefined}
			needs="devices:manage"
			data-testid="grant-save"
			onclick={save}>{lost.length ? 'Lower it and save' : 'Save'}</Button
		>
	{/snippet}
</SheetDialog>
