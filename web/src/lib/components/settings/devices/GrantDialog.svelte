<script lang="ts">
	// "Change what it may do" of a token's row in Settings › Devices: the
	// workspaces it sees and the grant as they are saved, the picker over
	// the grant with the `+N −M` marks, and Save once something differs
	// (only what differs is asked of the hub). Lowering this device's own
	// token, or narrowing what it sees, is said before it is saved: from
	// here it cannot be taken back.
	import { untrack } from 'svelte';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { regrantToken, type Token } from '#lib/api/index.js';
	import SheetDialog from '#lib/components/app/SheetDialog.svelte';
	import GrantField from '#lib/components/permissions/GrantField.svelte';
	import SelectionDiff from '#lib/components/permissions/SelectionDiff.svelte';
	import WorkspacesField from '#lib/components/permissions/WorkspacesField.svelte';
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
	import {
		limitChange,
		limitOf,
		limitProblem,
		listed,
		sameLimit,
		type Limit
	} from '#lib/permissions/sight.js';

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
	let savedLimit = $state<Limit>(null);
	let limit = $state<Limit>(null);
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
			savedLimit = limitOf(opened);
			limit = limitOf(opened);
			busy = false;
			error = '';
		});
	});

	const what = $derived(shown?.kind === 'key' ? 'key' : 'device');
	const problem = $derived(grantProblem(grant) ?? limitProblem(limit));
	const regranted = $derived(!sameGrant(grant, saved));
	const moved = $derived(!sameLimit(limit, savedLimit));
	const changed = $derived(regranted || moved);
	const diff = $derived(
		selectionDiff(
			[...saved.codes, ...taken(grant.codes, saved.codes)],
			new Set(saved.codes),
			new Set(grant.codes)
		)
	);
	/** What this device's own token would give up. */
	const lost = $derived(shown?.current ? taken(saved.codes, grant.codes) : []);
	/** The workspaces this device's own token would see no more: null for
	 * all but the ones ticked (it saw all), else the ones unticked. */
	const unseen = $derived.by(() => {
		const now = limit;
		if (!shown?.current || now === null) return [];
		return savedLimit === null ? null : savedLimit.filter((name) => !now.includes(name));
	});
	const narrowed = $derived(unseen === null || unseen.length > 0);
	const lowers = $derived(lost.length > 0 || narrowed);

	async function save() {
		if (!shown || busy || problem || !changed) return;
		busy = true;
		error = '';
		try {
			await regrantToken(shown.id, {
				...(regranted ? grantBody(grant) : {}),
				...limitChange(savedLimit, limit)
			});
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
	title="What {shown?.label ?? 'it'} may do and sees"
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
			only what it holds and sees.
		{:else}
			It takes effect at once: a live view the {what} holds open is ended and comes back with the new
			grant.
		{/if}
	{/snippet}

	<div class="flex flex-col gap-4">
		<WorkspacesField bind:limit saved={savedLimit} codes={grant.codes} disabled={busy} />
		<GrantField bind:grant {saved} disabled={busy} />
	</div>

	{#snippet notice()}
		{#if lowers}
			<p
				class="my-2 rounded-md border border-critical/40 bg-critical/10 px-3 py-2 text-sm"
				role="alert"
				data-testid="grant-own-warning"
			>
				{#if lost.length}
					This lowers what this {what} itself may do, by {plural(lost.length, 'permission')}, and it
					cannot be undone from here: a token hands out only what it holds.
					{#if lost.includes('devices:manage')}
						Without <code class="font-mono">devices:manage</code> it changes no token any more, its own
						included: another device that may has to give it back.
					{/if}
				{/if}
				{#if narrowed}
					This {what} itself then sees {unseen === null
						? `only ${listed(limit ?? [])}`
						: `${listed(unseen)} no more`}, and it cannot be undone from here: a token hands out
					only what it sees.
				{/if}
			</p>
		{:else if regranted && !diff}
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
		{#if changed}
			<!-- NOTE: the footer stacks from its end on a phone: last there is the top, above the buttons -->
			<span
				class="me-auto flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground max-sm:order-last max-sm:ms-auto max-sm:justify-center"
				data-testid="grant-unsaved"
			>
				Not saved yet:
				{#if diff}<SelectionDiff {diff} />{/if}
				{#if moved}<span>{diff ? 'and ' : ''}what it sees</span>{/if}
				{#if !diff && !moved}<span>how it is held</span>{/if}
			</span>
		{/if}
		<Button variant="outline" onclick={onclose}>Cancel</Button>
		<Button
			variant={lowers ? 'destructive' : 'default'}
			disabled={busy || !changed || problem !== undefined}
			needs="devices:manage"
			data-testid="grant-save"
			onclick={save}>{lowers ? 'Lower it and save' : 'Save'}</Button
		>
	{/snippet}
</SheetDialog>
