<script lang="ts">
	// Settings › Devices: this device (its token and signing out, the panel
	// as an app), pairing one more (a token per link), a key for a program
	// (shown once), and every device and key with a token: renamed and
	// revoked here. Push is under Notifications.
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import { access, needs } from '#lib/access.svelte.js';
	import { clearToken, setToken, tokenFrom, Unauthorized } from '#lib/api/client.js';
	import {
		endSelf,
		fetchPush,
		fetchTokens,
		mintKey,
		mintToken,
		relabelToken,
		revokeToken,
		type Devices,
		type MintedKey,
		type Pairing,
		type Preset,
		type PushInfo,
		type Token
	} from '#lib/api/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { fmtDuration, fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { grantLabel, KEY_LIVES, PRESETS } from '#lib/permissions.js';
	import { privacy, REVEAL_MINUTES } from '#lib/private.svelte.js';
	import { pwa } from '#lib/pwa.svelte.js';
	import { deviceName } from '#lib/settings.js';
	import DeviceRow from './kit/DeviceRow.svelte';
	import SettingRow from './kit/SettingRow.svelte';
	import SettingsGroup from './kit/SettingsGroup.svelte';
	import SharedSetting from './kit/SharedSetting.svelte';

	let label = $state('Phone');
	let pairing = $state<Pairing | null>(null);
	let pairError = $state('');
	let copied = $state(false);
	let keyLabel = $state('');
	let keyPreset = $state<string>('read-only');
	let keyDays = $state('30');
	let minted = $state<MintedKey | null>(null);
	let keyError = $state('');
	let keyCopied = $state(false);
	let devices = $state<Devices | null>(null);
	let devicesError = $state('');
	let editId = $state<number | null>(null);
	let editLabel = $state('');
	let editRef = $state<HTMLInputElement | null>(null);
	let saving = $state(false);
	let revoking = $state<Token | null>(null);
	let leaving = $state(false);
	let push = $state<PushInfo | null>(null);
	let status = $state('');
	let busy = $state(false);

	/** Why the list cannot be read; nothing when it can. */
	const unread = $derived(access.me ? access.why('devices:read') : undefined);
	/** Why a token cannot be renamed or revoked from here: it holds what
	 * this one lacks (the hub refuses that); nothing when it can. */
	const above = (t: Token) =>
		t.codes.some((code) => !access.can(code))
			? `${access.who} may not change a token that holds more than its own`
			: undefined;

	function failed(e: unknown, set: (message: string) => void) {
		if (e instanceof Unauthorized) live.needToken = true;
		else set((e as Error).message);
	}

	async function load() {
		if (!access.can('devices:read')) return;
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

	$effect(() => {
		editRef?.select();
	});

	/** A fresh token for one more device, shown this once. */
	async function newLink() {
		busy = true;
		pairError = '';
		copied = false;
		try {
			pairing = await mintToken(label.trim() || 'New device');
			await load();
		} catch (e) {
			failed(e, (m) => (pairError = m));
		} finally {
			busy = false;
		}
	}

	/** A key for a program, its secret shown this once. */
	async function newKey() {
		busy = true;
		keyError = '';
		keyCopied = false;
		minted = null;
		try {
			minted = await mintKey(keyLabel.trim() || 'New key', keyPreset as Preset, Number(keyDays));
			await load();
		} catch (e) {
			failed(e, (m) => (keyError = m));
		} finally {
			busy = false;
		}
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

	function edit(t: Token) {
		editId = t.id;
		editLabel = t.label;
	}

	/** Renames the device being edited; the field stays open when that fails. */
	async function saveLabel() {
		const id = editId;
		if (id === null || saving) return;
		const value = editLabel.trim();
		const was = devices?.tokens.find((t) => t.id === id);
		if (!value || !was || value === was.label) {
			editId = null;
			return;
		}
		saving = true;
		devicesError = '';
		try {
			const { token } = await relabelToken(id, value);
			if (devices) devices.tokens = devices.tokens.map((t) => (t.id === id ? token : t));
			editId = null;
		} catch (e) {
			failed(e, (m) => (devicesError = m));
		} finally {
			saving = false;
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

	/** What holds a token: the browser by its name; for a key the program's
	 * own word for itself when it is no browser. */
	function holder(t: Token) {
		const browser = deviceName(t.user_agent);
		if (t.kind !== 'key' || browser !== 'unknown device') return browser;
		return t.user_agent?.split(' ')[0] || 'A key';
	}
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
	<SettingRow id="devices.pair" label="A new link" help="Named for the device it is for." wide>
		<div class="flex flex-col gap-2">
			<form
				class="flex flex-wrap gap-2"
				onsubmit={(e) => {
					e.preventDefault();
					newLink();
				}}
			>
				<Input
					bind:value={label}
					class="h-8 max-w-48"
					placeholder="Label"
					aria-label="Label of the new device"
					maxlength={60}
				/>
				<Button type="submit" size="sm" disabled={busy} needs="devices:manage">New link</Button>
			</form>
			{#if pairing}
				<img
					class="w-48 rounded-md bg-white p-2"
					alt="QR code of the link below"
					src="data:image/svg+xml;charset=utf-8,{encodeURIComponent(pairing.svg)}"
				/>
				<code class="rounded bg-muted px-2 py-1 font-mono text-xs break-all">{pairing.url}</code>
				<div class="flex flex-wrap items-center gap-2">
					<Button
						variant="outline"
						size="sm"
						onclick={async () => {
							await navigator.clipboard?.writeText(pairing!.url);
							copied = true;
						}}>{copied ? 'Copied' : 'Copy link'}</Button
					>
					<span class="text-xs text-muted-foreground">
						For "{pairing.token.label}"; unopened, it expires {pairing.token.expires_at
							? `in ${fmtDuration(pairing.token.expires_at - live.now)}`
							: 'never'}.
					</span>
				</div>
			{:else if pairError}
				<p class="text-sm text-destructive" role="alert">{pairError}</p>
			{/if}
		</div>
	</SettingRow>
</SettingsGroup>

<SettingsGroup id="devices-key" title="Make a key">
	{#snippet description()}
		A key is for a program rather than a device: the panel's dev server (<code class="font-mono"
			>just panel-live</code
		>), a script. It works at once, is shown here this one time, and the hub keeps only its hash.
	{/snippet}
	<SettingRow
		id="devices.key"
		label="A new key"
		help="Named for what uses it, with what it may do and how long it lives."
		wide
	>
		<div class="flex flex-col gap-2">
			<form
				class="flex flex-wrap gap-2"
				onsubmit={(e) => {
					e.preventDefault();
					newKey();
				}}
			>
				<Input
					bind:value={keyLabel}
					class="h-8 max-w-48"
					placeholder="Label"
					aria-label="Label of the new key"
					maxlength={60}
				/>
				<SmartSelect
					bind:value={keyPreset}
					options={PRESETS.map((p) => ({ value: p.name, label: p.label, hint: p.description }))}
					label="What the key may do"
					class="h-8 w-36 text-sm"
				/>
				<SmartSelect
					bind:value={keyDays}
					options={KEY_LIVES.map((l) => ({ value: String(l.days), label: l.label }))}
					label="How long the key lives"
					class="h-8 w-36 text-sm"
				/>
				<Button type="submit" size="sm" disabled={busy} needs="devices:manage" data-testid="key-new"
					>New key</Button
				>
			</form>
			{#if minted}
				<code
					class="rounded bg-muted px-2 py-1 font-mono text-xs break-all"
					data-testid="key-secret">{minted.secret}</code
				>
				<div class="flex flex-wrap items-center gap-2">
					<Button
						variant="outline"
						size="sm"
						onclick={async () => {
							await navigator.clipboard?.writeText(minted!.secret);
							keyCopied = true;
						}}>{keyCopied ? 'Copied' : 'Copy key'}</Button
					>
					<span class="text-xs text-muted-foreground">
						For "{minted.token.label}" ({grantLabel(minted.token).toLowerCase()}); it expires {minted
							.token.expires_at
							? `in ${fmtDuration(minted.token.expires_at - live.now)}`
							: 'never'}. Copy it now: it is not shown again.
					</span>
				</div>
			{:else if keyError}
				<p class="text-sm text-destructive" role="alert">{keyError}</p>
			{/if}
		</div>
	</SettingRow>
</SettingsGroup>

<SettingsGroup id="devices-all" title="Connected devices and keys">
	{#snippet description()}
		Each device paired with a link of its own, and each key. Revoking signs a device out at its next
		request and ends its push notifications; a revoked key stops working at once.
	{/snippet}
	{#if devices?.tokens.length}
		{#each devices.tokens as t (t.id)}
			<div class="flex flex-wrap items-center gap-x-3 gap-y-1 py-2.5" data-testid="device">
				<div class="flex min-w-0 flex-1 flex-col gap-0.5">
					<div class="flex items-center gap-2 text-sm">
						{#if editId === t.id}
							<form
								class="flex min-w-0 flex-1 flex-wrap items-center gap-1.5"
								onsubmit={(e) => {
									e.preventDefault();
									saveLabel();
								}}
							>
								<Input
									bind:ref={editRef}
									bind:value={editLabel}
									class="h-7 max-w-56"
									aria-label="Name of {t.label}"
									maxlength={60}
									disabled={saving}
									onkeydown={(e) => {
										if (e.key === 'Escape') editId = null;
									}}
								/>
								<Button
									type="submit"
									size="xs"
									disabled={saving || !editLabel.trim()}
									needs="devices:manage">Save</Button
								>
								<Button type="button" variant="ghost" size="xs" onclick={() => (editId = null)}
									>Cancel</Button
								>
							</form>
						{:else}
							<span class="truncate font-medium">{t.label}</span>
							<Button
								variant="ghost"
								size="icon-xs"
								aria-label="Rename {t.label}"
								title={above(t) ?? 'Rename'}
								disabled={above(t) !== undefined}
								needs="devices:manage"
								onclick={() => edit(t)}><PencilIcon /></Button
							>
						{/if}
						{#if t.current}<Badge variant="secondary">this device</Badge>{/if}
						{#if t.kind === 'key'}<Badge variant="outline" data-testid="device-kind">key</Badge
							>{/if}
						<Badge
							variant={t.preset === 'owner' ? 'outline' : 'secondary'}
							title={t.preset ? undefined : t.codes.join(', ')}
							data-testid="device-grant">{grantLabel(t).toLowerCase()}</Badge
						>
						{#if t.kind === 'device' && t.expires_at}<Badge variant="outline">link not opened</Badge
							>{/if}
					</div>
					<div class="text-xs text-muted-foreground">
						{holder(t)} · added {fmtStamp(t.created_at)} ·
						{#if t.kind === 'device' && t.expires_at}
							expires in {fmtDuration(t.expires_at - live.now)}
						{:else if t.last_seen_at}
							seen {fmtDuration(live.now - t.last_seen_at)} ago
						{:else}
							never seen
						{/if}
						{#if t.kind === 'key' && t.expires_at}
							· expires in {fmtDuration(t.expires_at - live.now)}
						{/if}
						{#if pushOn(t)}· push on{/if}
					</div>
				</div>
				<Button
					variant="outline"
					size="xs"
					disabled={busy || above(t) !== undefined}
					title={above(t)}
					needs="devices:manage"
					onclick={() => (revoking = t)}>Revoke</Button
				>
			</div>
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
				{:else if revoking?.kind === 'key'}
					The key stops working at once: whatever uses it is refused at its next request.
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
