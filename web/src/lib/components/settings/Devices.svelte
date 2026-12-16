<script lang="ts">
	// Settings › Devices: this device (its token and signing out, the panel
	// as an app), pairing one more and making a key for a program (a dialog
	// each: a name, what the token may do, a key's life; what is made is
	// shown once), and every device and key with a token: renamed, given
	// another grant, renewed and revoked here. Push is under Notifications.
	import { access, needs } from '#lib/access.svelte.js';
	import { clearToken, setToken, tokenFrom, Unauthorized } from '#lib/api/client.js';
	import {
		endSelf,
		fetchPush,
		fetchTokens,
		mintToken,
		revokeToken,
		type Devices,
		type Permission,
		type PushInfo,
		type Token,
		type TokenKind
	} from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { Onlooker } from '#lib/permissions/tokens.js';
	import { privacy, REVEAL_MINUTES } from '#lib/private.svelte.js';
	import { pwa } from '#lib/pwa.svelte.js';
	import { deviceName } from '#lib/settings.js';
	import GrantDialog from './devices/GrantDialog.svelte';
	import GrantListDialog from './devices/GrantListDialog.svelte';
	import NewTokenDialog from './devices/NewTokenDialog.svelte';
	import RenewDialog from './devices/RenewDialog.svelte';
	import TokenRow from './devices/TokenRow.svelte';
	import DeviceRow from './kit/DeviceRow.svelte';
	import SettingRow from './kit/SettingRow.svelte';
	import SettingsGroup from './kit/SettingsGroup.svelte';
	import SharedSetting from './kit/SharedSetting.svelte';

	/** The dialog that makes a token, by what it makes; `making` shows it. */
	let newKind = $state<TokenKind>('key');
	let making = $state(false);
	let devices = $state<Devices | null>(null);
	let devicesError = $state('');
	/** The token one of the row's dialogs is open for. */
	let listing = $state<Token | null>(null);
	let granting = $state<Token | null>(null);
	let renewing = $state<Token | null>(null);
	let revoking = $state<Token | null>(null);
	let leaving = $state(false);
	let push = $state<PushInfo | null>(null);
	let status = $state('');
	let busy = $state(false);

	/** Why the list cannot be read; nothing when it can. */
	const unread = $derived(access.me ? access.why('devices:read') : undefined);
	/** Who looks at the list: a row's actions are off for a token out of its reach. */
	const onlooker = $derived<Onlooker>({
		who: access.who,
		held: new Set<Permission>(access.me?.codes),
		devKey: access.devKey
	});

	function failed(e: unknown, set: (message: string) => void) {
		if (e instanceof Unauthorized) live.needToken = true;
		else set((e as Error).message);
	}

	async function load() {
		if (!access.can('devices:read')) {
			// NOTE: also after this device gave the permission up: the list it read is not kept
			devices = null;
			return;
		}
		try {
			devices = await fetchTokens();
			devicesError = '';
			// NOTE: only to say which devices have push on
			push = pwa.pushSupported ? await fetchPush() : null;
		} catch (e) {
			failed(e, (m) => (devicesError = m));
		}
	}

	$effect(() => {
		if (live.ready) load();
	});

	function make(kind: TokenKind) {
		newKind = kind;
		making = true;
	}

	/** Swaps the shared token for one of this device's own; the push
	 * subscription follows it. */
	async function ownToken() {
		busy = true;
		status = '';
		try {
			const minted = await mintToken(deviceName(navigator.userAgent));
			setToken(tokenFrom(minted.url));
			await pwa.syncSubscription();
			await load();
		} catch (e) {
			failed(e, (m) => (status = m));
		} finally {
			busy = false;
		}
	}

	async function revoke(t: Token) {
		busy = true;
		try {
			await revokeToken(t.id);
			revoking = null;
			if (t.current) {
				clearToken();
				live.signOut();
				return;
			}
			await load();
		} catch (e) {
			failed(e, (m) => (devicesError = m));
		} finally {
			busy = false;
		}
	}

	/** Ends this device's own token: any token may, whatever else it may do. */
	async function signOut() {
		if (access.devKey) return;
		busy = true;
		status = '';
		try {
			await endSelf();
			leaving = false;
			clearToken();
			live.signOut();
		} catch (e) {
			failed(e, (m) => (status = m));
		} finally {
			busy = false;
		}
	}

	const pushOn = (t: Token) => push?.subscriptions.some((s) => s.token_id === t.id) ?? false;
</script>

<SettingsGroup id="devices-this" title="This device" where="device">
	<DeviceRow key="device.token">
		{#snippet note()}
			{#if access.me?.kind === 'bootstrap'}
				It is on the hub's configured token, shared with whoever has it, which cannot be revoked by
				itself.
			{:else if access.me && access.devKey}
				The dev server signs this machine's requests with this key (<code>just panel-live</code>):
				it is not this browser's to sign out with.
			{:else if access.me?.kind === 'key'}
				Signing out ends this key, wherever it is used: a new one is made in these settings by
				someone who may.
			{:else if access.me}
				Signing out ends its token: to come back, pair it again.
			{/if}
			{#if status}<span class="text-destructive" role="alert">{status}</span>{/if}
		{/snippet}
		{#if access.me?.kind === 'bootstrap'}
			<Button size="sm" disabled={busy} needs="devices:manage" onclick={ownToken}
				>Give it its own token</Button
			>
		{:else if access.me}
			<span class="flex flex-wrap items-center gap-2 sm:justify-end">
				<span class="text-sm" data-testid="device-self"
					>{access.me.kind === 'key' ? 'A key' : 'Its own'}, as
					<span class="font-medium">{access.me.label}</span></span
				>
				{#if !access.devKey}
					<Button
						variant="outline"
						size="sm"
						disabled={busy}
						data-testid="sign-out"
						onclick={() => (leaving = true)}>Sign out</Button
					>
				{/if}
			</span>
		{:else}
			<span class="text-sm text-muted-foreground">…</span>
		{/if}
	</DeviceRow>
	<DeviceRow key="device.install">
		{#if pwa.installPrompt}
			<Button variant="outline" size="sm" onclick={() => pwa.install()}>Install</Button>
		{:else if pwa.installed}
			<span class="text-sm text-muted-foreground">Installed</span>
		{:else}
			<span class="text-sm text-muted-foreground">From the browser's menu: Add to Home screen</span>
		{/if}
	</DeviceRow>
</SettingsGroup>

<SettingsGroup id="devices-private" title="Private projects" where="device">
	{#snippet description()}
		A project marked private on its Settings tab stays out of other projects' sessions, and out of
		this device too unless it shows private projects: its sessions, notes, history, worktrees and
		the text of its notifications.
		{#if privacy.view}
			{privacy.view.count === 0
				? 'No project is private now.'
				: privacy.view.count === 1
					? 'One project is private.'
					: `${privacy.view.count} projects are private.`}
		{/if}
	{/snippet}
	<DeviceRow key="device.private">
		{#snippet note()}
			{#if privacy.view?.shared_token}
				A device on the shared token never shows them: give it its own token above.
			{/if}
			{#if privacy.error}<span class="text-destructive" role="alert">{privacy.error}</span>{/if}
		{/snippet}
		<Switch
			checked={Boolean(privacy.view?.show)}
			disabled={!privacy.view || privacy.view.shared_token || privacy.busy}
			aria-label="Show private projects on this device"
			onCheckedChange={(on) => privacy.setShow(on)}
			{...needs('private:view')}
		/>
	</DeviceRow>
	<SettingRow
		id="devices.reveal"
		label="Show them for a while"
		help="For {REVEAL_MINUTES} minutes, then they are left out again; Shift P outside a field does the same."
	>
		{#if privacy.view?.show}
			<span class="text-sm text-muted-foreground">Always shown here</span>
		{:else if privacy.revealing}
			<Button
				size="sm"
				variant="outline"
				disabled={privacy.busy}
				needs="private:view"
				onclick={() => privacy.hide()}>Hide them ({privacy.minutesLeft} min left)</Button
			>
		{:else}
			<Button
				size="sm"
				variant="outline"
				disabled={!privacy.view || privacy.view.shared_token || privacy.busy}
				needs="private:view"
				onclick={() => privacy.reveal()}>Show for {REVEAL_MINUTES} minutes</Button
			>
		{/if}
	</SettingRow>
</SettingsGroup>

<SettingsGroup id="devices-desktops" title="Private projects on the desktop" where="shared">
	{#snippet description()}
		The machines' own desktops (the DankMaterialShell bar, the Windows tray) show private projects'
		sessions unless the machine is listed here: a laptop at work, say.
	{/snippet}
	<SharedSetting key="private.desktops" />
</SettingsGroup>

<SettingsGroup id="devices-connect" title="Connect a device">
	{#snippet description()}
		Every link pairs one device with a token of its own and works for an hour until it is opened.
		Scan it with the phone's camera while it is on the same network or VPN.
	{/snippet}
	<SettingRow
		id="devices.pair"
		label="A new link"
		help="Named for the device it is for, with what the device may do: everything, unless picked otherwise."
		small
	>
		<Button size="sm" needs="devices:manage" data-testid="link-new" onclick={() => make('device')}
			>New link</Button
		>
	</SettingRow>
</SettingsGroup>

<SettingsGroup id="devices-key" title="Make a key">
	{#snippet description()}
		A key is for a program rather than a device: the panel's dev server (<code class="font-mono"
			>just panel-live</code
		>), a script. It works at once, is shown one time, and the hub keeps only its hash.
	{/snippet}
	<SettingRow
		id="devices.key"
		label="A new key"
		help="Named for what uses it, with what it may do (it only reads, unless picked otherwise) and how long it lives."
		small
	>
		<Button size="sm" needs="devices:manage" data-testid="key-new" onclick={() => make('key')}
			>New key</Button
		>
	</SettingRow>
</SettingsGroup>

<SettingsGroup id="devices-all" title="Connected devices and keys">
	{#snippet description()}
		Each device paired with a link of its own, and each key, with what it may do. Revoking signs a
		device out at its next request and ends its push notifications; a revoked key stops working at
		once. A key past its end is kept for a week, to be renewed or revoked.
	{/snippet}
	{#if devices?.tokens.length}
		{#each devices.tokens as t (t.id)}
			<TokenRow
				token={t}
				{onlooker}
				pushOn={pushOn(t)}
				{busy}
				onchanged={load}
				onaction={(action) => {
					if (action === 'list') listing = t;
					else if (action === 'grant') granting = t;
					else if (action === 'renew') renewing = t;
					else revoking = t;
				}}
			/>
		{/each}
	{:else if devices}
		<p class="py-3 text-sm text-muted-foreground">
			No device or key has a token of its own yet; every one is on the shared token.
		</p>
	{:else if unread}
		<p class="py-3 text-sm text-muted-foreground" role="status" data-testid="area-denied">
			{access.who} may not read the devices and keys: missing <code>devices:read</code>.
		</p>
	{:else if !devicesError}
		<p class="py-3 text-sm text-muted-foreground">Loading…</p>
	{/if}
	{#if devicesError}
		<p class="py-3 text-sm text-destructive" role="alert">{devicesError}</p>
	{/if}
</SettingsGroup>

<NewTokenDialog bind:open={making} kind={newKind} onmade={load} />
<GrantListDialog token={listing} onclose={() => (listing = null)} />
<GrantDialog token={granting} onclose={() => (granting = null)} onsaved={load} />
<RenewDialog token={renewing} onclose={() => (renewing = null)} onsaved={load} />

<Dialog.Root
	open={revoking !== null}
	onOpenChange={(open) => {
		if (!open) revoking = null;
	}}
>
	<Dialog.Content>
		<Dialog.Header>
			<Dialog.Title>
				{revoking?.current ? 'Sign this device out?' : `Revoke ${revoking?.label ?? ''}?`}
			</Dialog.Title>
			<Dialog.Description>
				{#if revoking?.current && revoking.kind !== 'key'}
					This signs this device out: its token stops working and its push notifications end. To
					come back, pair it again from another device or with
					<code class="font-mono">ccdash url --hub --qr</code>.
				{:else if revoking?.ended}
					The key has ended already: revoked, it is off the list and cannot be renewed any more.
				{:else if revoking?.kind === 'key'}
					The key stops working at once: whatever uses it is refused at its next request.
				{:else if revoking?.expires_at}
					<!-- NOTE: a device's expiry is its link's hour: nobody opened it yet -->
					The link stops working; nothing was paired with it.
				{:else}
					The device loses access at its next request and its push notifications end.
				{/if}
			</Dialog.Description>
		</Dialog.Header>
		<Dialog.Footer>
			<Button variant="outline" onclick={() => (revoking = null)}>Cancel</Button>
			<Button
				variant="destructive"
				disabled={busy}
				needs="devices:manage"
				onclick={() => revoking && revoke(revoking)}>Revoke</Button
			>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={leaving}>
	<Dialog.Content>
		<Dialog.Header>
			<Dialog.Title>Sign this device out?</Dialog.Title>
			<Dialog.Description>
				{#if access.me?.kind === 'key'}
					The key stops working, here and wherever else it is used. To come back, someone who may (<code
						class="font-mono">devices:manage</code
					>) makes a new key in these settings.
				{:else}
					Its token stops working and its push notifications end. To come back, pair it again from
					another device or with
					<code class="font-mono">ccdash url --hub --qr</code>.
				{/if}
			</Dialog.Description>
		</Dialog.Header>
		{#if status}<p class="text-sm text-destructive" role="alert">{status}</p>{/if}
		<Dialog.Footer>
			<Button variant="outline" onclick={() => (leaving = false)}>Cancel</Button>
			<Button variant="destructive" disabled={busy} data-testid="sign-out-confirm" onclick={signOut}
				>Sign out</Button
			>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
