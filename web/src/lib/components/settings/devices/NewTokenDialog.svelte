<script lang="ts">
	// "New key" and "New link" of Settings › Devices: a name, what the
	// token may do, which workspaces it sees, and for a key how long it
	// lives. What is made is shown this one time (a key's secret; a
	// device's link with its QR code), and the dialog then closes by its
	// button alone.
	import { untrack } from 'svelte';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import {
		mintKey,
		mintToken,
		type MintedKey,
		type Pairing,
		type Permission,
		type TokenKind
	} from '#lib/api/index.js';
	import SheetDialog from '#lib/components/app/SheetDialog.svelte';
	import GrantField from '#lib/components/permissions/GrantField.svelte';
	import WorkspacesField from '#lib/components/permissions/WorkspacesField.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { fmtDuration } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { grantLabel, KEY_LIVES, PRESETS } from '#lib/permissions.js';
	import {
		grantBody,
		grantProblem,
		OWN_SET,
		startingGrant,
		type Grant
	} from '#lib/permissions/grant.js';
	import {
		limitBody,
		limitProblem,
		seesLabel,
		startingLimit,
		type Limit
	} from '#lib/permissions/sight.js';

	let {
		open = $bindable(false),
		kind,
		onmade
	}: {
		/** Whether it is shown. */
		open?: boolean;
		/** What is made: a key for a program, or a device's link. */
		kind: TokenKind;
		/** A token was made: the list is read again. */
		onmade: () => void | Promise<void>;
	} = $props();

	const isKey = $derived(kind === 'key');

	let label = $state('');
	let grant = $state<Grant>({ choice: OWN_SET, codes: [] });
	let limit = $state<Limit>(null);
	let days = $state('30');
	let busy = $state(false);
	let error = $state('');
	let key = $state<MintedKey | null>(null);
	let link = $state<Pairing | null>(null);
	let copied = $state(false);

	const made = $derived(key ?? link);
	const problem = $derived(grantProblem(grant) ?? limitProblem(limit));

	/** Every opening starts afresh: a key reads only, a device is the
	 * owner's, and both see what their maker sees. */
	function start() {
		label = '';
		grant = startingGrant(
			isKey ? 'read-only' : 'owner',
			PRESETS,
			new Set<Permission>(access.me?.codes)
		);
		limit = startingLimit(access.me?.workspaces);
		days = '30';
		busy = false;
		error = '';
		forget();
	}

	/** What was shown once is not kept past the dialog. */
	function forget() {
		key = null;
		link = null;
		copied = false;
	}

	$effect(() => {
		// NOTE: untracked, or a change of what this token holds would empty an open form
		if (open) untrack(start);
	});

	async function make() {
		if (busy || problem || !access.can('devices:manage')) return;
		busy = true;
		error = '';
		try {
			const [body, sees] = [grantBody(grant), limitBody(limit)];
			if (isKey) key = await mintKey(label.trim() || 'New key', body, Number(days), sees);
			else link = await mintToken(label.trim() || 'New device', body, sees);
			await onmade();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	async function copy(text: string) {
		await navigator.clipboard?.writeText(text);
		copied = true;
	}

	const ends = (at: number | null) => (at ? `in ${fmtDuration(at - live.now)}` : 'never');
	/** What the made token may do and sees, in a few words. */
	const terms = $derived.by(() => {
		if (!made) return '';
		const sees = seesLabel(
			{ ...made.token, workspaces: live.wsNames(made.token.workspaces) },
			access.who,
			Infinity
		);
		return grantLabel(made.token).toLowerCase() + (sees ? `, ${sees}` : '');
	});
</script>

<SheetDialog
	bind:open
	title={made ? (isKey ? 'The new key' : 'The new link') : isKey ? 'New key' : 'New link'}
	stays={made !== null}
	tall={made === null}
	onclosed={forget}
	data-testid="token-new"
>
	{#snippet description()}
		{#if made}
			Shown this one time: the hub keeps only its hash.
		{:else if isKey}
			A key is for a program rather than a device. It works at once and is shown one time.
		{:else}
			A link pairs one device with a token of its own, and works for an hour until it is opened.
		{/if}
	{/snippet}

	{#if key}
		<div class="flex flex-col gap-3">
			<code class="rounded bg-muted px-2 py-1 font-mono text-xs break-all" data-testid="key-secret"
				>{key.secret}</code
			>
			<div class="flex flex-wrap items-center gap-2">
				<Button variant="outline" size="sm" onclick={() => copy(key!.secret)}
					>{copied ? 'Copied' : 'Copy key'}</Button
				>
				<span class="text-xs text-muted-foreground">
					For "{key.token.label}" ({terms}); it ends {ends(key.token.expires_at)}. Copy it now: it
					is not shown again.
				</span>
			</div>
		</div>
	{:else if link}
		<div class="flex flex-col gap-3">
			<img
				class="w-48 rounded-md bg-white p-2"
				alt="QR code of the link below"
				src="data:image/svg+xml;charset=utf-8,{encodeURIComponent(link.svg)}"
			/>
			<code class="rounded bg-muted px-2 py-1 font-mono text-xs break-all" data-testid="pair-link"
				>{link.url}</code
			>
			<div class="flex flex-wrap items-center gap-2">
				<Button variant="outline" size="sm" onclick={() => copy(link!.url)}
					>{copied ? 'Copied' : 'Copy link'}</Button
				>
				<span class="text-xs text-muted-foreground">
					For "{link.token.label}" ({terms}); unopened, it stops working {ends(
						link.token.expires_at
					)}. Scan it with the device's camera while it is on the same network or VPN.
				</span>
			</div>
		</div>
	{:else}
		<!-- NOTE: no form: Enter makes the token from its name alone, never from the search or a choice -->
		<div class="flex flex-col gap-4">
			<div class="grid gap-3 sm:grid-cols-2">
				<label class="flex flex-col gap-1 text-sm font-medium">
					Name
					<Input
						bind:value={label}
						placeholder={isKey ? 'New key' : 'New device'}
						maxlength={60}
						autocomplete="off"
						data-testid="token-label"
						onkeydown={(e) => {
							if (e.key === 'Enter') void make();
						}}
					/>
					<span class="text-xs font-normal text-muted-foreground">
						{isKey ? 'For what uses it.' : 'For the device it is for.'}
					</span>
				</label>
				{#if isKey}
					<label class="flex flex-col gap-1 text-sm font-medium">
						It lives
						<SmartSelect
							bind:value={days}
							options={KEY_LIVES.map((l) => ({ value: String(l.days), label: l.label }))}
							label="How long the key lives"
						/>
						<span class="text-xs font-normal text-muted-foreground">
							Counted from now; it can be renewed.
						</span>
					</label>
				{/if}
			</div>
			<WorkspacesField bind:limit codes={grant.codes} disabled={busy} />
			<GrantField bind:grant disabled={busy} />
		</div>
	{/if}

	{#snippet notice()}
		{#if !made}
			{#if error}
				<p class="py-2 text-sm text-destructive" role="alert">{error}</p>
			{:else if problem}
				<p class="py-2 text-xs text-muted-foreground">{problem}.</p>
			{/if}
		{/if}
	{/snippet}

	{#snippet footer()}
		{#if made}
			<Button data-testid="token-done" onclick={() => (open = false)}>Done</Button>
		{:else}
			<Button variant="outline" onclick={() => (open = false)}>Cancel</Button>
			<Button
				disabled={busy || problem !== undefined}
				needs="devices:manage"
				data-testid="token-make"
				onclick={make}>{isKey ? 'Make the key' : 'Make the link'}</Button
			>
		{/if}
	{/snippet}
</SheetDialog>
