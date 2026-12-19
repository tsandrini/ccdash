<script lang="ts">
	// Settings › Notifications: what notifies at all and after how long
	// (shared: the hub decides it once for every device), push on this
	// device, whether it stands at the desk (told sooner) and the kinds it
	// wants of those, and every device the hub sends to with how the last
	// one went.
	import { access, needs } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import {
		fetchPush,
		fetchTokens,
		setPushPrefs,
		testPush,
		type Devices,
		type PushInfo
	} from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { fmtDuration } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { CATEGORIES, wants } from '#lib/notify.js';
	import { pwa } from '#lib/pwa.svelte.js';
	import { deviceName } from '#lib/settings.js';
	import { shared } from '#lib/settings.svelte.js';
	import DeviceRow from './kit/DeviceRow.svelte';
	import SettingRow from './kit/SettingRow.svelte';
	import SettingsGroup from './kit/SettingsGroup.svelte';
	import SharedSetting from './kit/SharedSetting.svelte';

	let devices = $state<Devices | null>(null);
	let push = $state<PushInfo | null>(null);
	let pushError = $state('');
	let sub = $state<PushSubscription | null>(null);
	let status = $state('');
	let busy = $state(false);
	let prefsBusy = $state(false);

	function failed(e: unknown, set: (message: string) => void) {
		if (e instanceof Unauthorized) live.needToken = true;
		else set((e as Error).message);
	}

	async function load() {
		if (!pwa.pushSupported) return;
		// NOTE: which devices notify is read with the devices
		const unread = access.why('devices:read');
		if (unread !== undefined) return void (pushError = unread);
		try {
			push = await fetchPush();
			sub = await pwa.subscription();
			devices = await fetchTokens();
			pushError = '';
		} catch (e) {
			failed(e, (m) => (pushError = m));
		}
	}

	$effect(() => {
		// NOTE: read anew once the hub took the subscription again: it may hold a new answer
		void pwa.synced;
		if (live.ready) load();
	});

	/** Why push cannot be had here; nothing when it can. */
	const unable = $derived(
		!pwa.pushSupported
			? 'This browser has no Web Push.'
			: !isSecureContext
				? 'Push notifications need HTTPS.'
				: push && !push.enabled
					? "Push is off in the hub's configuration (push.enabled)."
					: Notification.permission === 'denied'
						? "Notifications are blocked for this site: allow them in the browser's settings for it (the icon beside the address), then reload. Nothing about notifications there means the browser blocks every site: in Firefox, allow this one in Page Info (Ctrl+I) › Permissions, or lift the block in Settings › Privacy & Security › Notifications."
						: ''
	);
	/** This device's subscription as the hub has it. */
	const mine = $derived(push?.subscriptions.find((s) => s.endpoint === sub?.endpoint) ?? null);

	async function togglePush() {
		if (!push?.key) return;
		busy = true;
		status = '';
		try {
			if (sub) {
				await pwa.disablePush(sub);
				sub = null;
			} else {
				sub = await pwa.enablePush(push.key);
			}
			push = await fetchPush();
		} catch (e) {
			failed(e, (m) => (status = m));
		} finally {
			busy = false;
		}
	}

	async function sendTest() {
		busy = true;
		try {
			const { results } = await testPush();
			const here = results.find((r) => r.endpoint === sub?.endpoint);
			status = !here
				? 'The hub does not know this device; turn push off and on.'
				: here.outcome === 'sent'
					? 'Sent; it shows in a moment.'
					: `Failed: ${'error' in here ? here.error : here.status}`;
			push = await fetchPush();
		} catch (e) {
			status = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	/** Mutes or unmutes one kind for this device; every kind on means "all". */
	async function toggleKind(id: (typeof CATEGORIES)[number]['id'], on: boolean) {
		if (!mine) return;
		const next = CATEGORIES.map((c) => c.id).filter((c) =>
			c === id ? on : wants(mine.categories, c)
		);
		prefsBusy = true;
		status = '';
		try {
			await setPushPrefs(mine.endpoint, {
				categories: next.length === CATEGORIES.length ? null : next
			});
			push = await fetchPush();
		} catch (e) {
			failed(e, (m) => (status = m));
		} finally {
			prefsBusy = false;
		}
	}

	/** Says whether this device stands at the desk: told sooner, or with the others. */
	async function setDesk(desk: boolean) {
		if (!mine) return;
		prefsBusy = true;
		status = '';
		try {
			await setPushPrefs(mine.endpoint, { desk });
			push = await fetchPush();
		} catch (e) {
			failed(e, (m) => (status = m));
		} finally {
			prefsBusy = false;
		}
	}

	const wait = (key: string) => fmtDuration(shared.get<number>(key) * 1000);

	const labelOf = (tokenId: number | null) =>
		devices?.tokens.find((t) => t.id === tokenId)?.label ?? null;
</script>

<SettingsGroup id="notify-what" title="What notifies" where="shared">
	{#snippet description()}
		What the hub sends at all, to any device. Each device then picks its kinds below.
	{/snippet}
	<SharedSetting key="notify.permissions" />
	<SharedSetting key="notify.questions" />
	<SharedSetting key="notify.plans" />
	<SharedSetting key="notify.turns" />
	<SharedSetting key="notify.delay_secs" />
	<SharedSetting key="notify.desk_delay_secs" />
	<SharedSetting key="notify.focused_delay_secs" />
	<SharedSetting key="notify.workspaces" />
</SettingsGroup>

<SettingsGroup id="notify-device" title="Push on this device" where="device">
	<DeviceRow key="device.push">
		{#snippet note()}
			{#if unable}{unable}{/if}
			{#if pushError}<span class="text-destructive">{pushError}</span>{/if}
			{#if status}<span role="status">{status}</span>{/if}
		{/snippet}
		{#if !unable && push}
			<div class="flex flex-wrap gap-1.5 sm:justify-end">
				{#if sub}<Button
						variant="outline"
						size="sm"
						disabled={busy}
						needs="push:manage"
						onclick={sendTest}>Send a test</Button
					>{/if}
				<Button
					size="sm"
					variant={sub ? 'outline' : 'default'}
					disabled={busy}
					needs="push:manage"
					data-testid="push-toggle"
					onclick={togglePush}>{sub ? 'Turn off' : 'Turn on'}</Button
				>
			</div>
		{:else}
			<span class="text-sm text-muted-foreground">{unable ? 'Not here' : '…'}</span>
		{/if}
	</DeviceRow>
	{#if sub && mine}
		<DeviceRow key="device.push_desk">
			{#snippet note()}
				{mine.desk
					? `Notified after ${wait('notify.desk_delay_secs')}.`
					: `Notified after ${wait('notify.delay_secs')}, with the phones.`}
				While the session's own window has focus, after {wait('notify.focused_delay_secs')}.
			{/snippet}
			<Switch
				checked={mine.desk}
				disabled={prefsBusy}
				aria-label="This device is at my desk"
				onCheckedChange={(on) => setDesk(on)}
				data-testid="push-desk"
				{...needs('push:manage')}
			/>
		</DeviceRow>
		<DeviceRow key="device.push_kinds" wide>
			{#snippet note()}
				A kind turned off under What notifies reaches no device.
			{/snippet}
			<div class="grid gap-x-6 gap-y-3 sm:grid-cols-2">
				{#each ['sessions', 'workspace'] as const as group (group)}
					<div class="flex flex-col gap-1.5">
						<span class="text-xs text-muted-foreground"
							>{group === 'sessions' ? 'Sessions' : 'Workspace sync'}</span
						>
						{#each CATEGORIES.filter((c) => c.group === group) as c (c.id)}
							<label class="flex items-center gap-2 text-sm">
								<Checkbox
									checked={wants(mine.categories, c.id)}
									disabled={prefsBusy}
									onCheckedChange={(on) => toggleKind(c.id, on === true)}
									{...needs('push:manage')}
								/>
								{c.label}
							</label>
						{/each}
					</div>
				{/each}
			</div>
		</DeviceRow>
	{/if}
</SettingsGroup>

{#if push?.subscriptions.length}
	<SettingsGroup id="notify-devices" title="Devices that are notified">
		{#snippet description()}
			Every device with push on, and how the last notification to it went.
		{/snippet}
		{#each push.subscriptions as d (d.id)}
			<SettingRow
				label={(labelOf(d.token_id) ?? deviceName(d.user_agent)) +
					(sub && d.endpoint === sub.endpoint ? ' (this device)' : '')}
				help={(d.desk ? 'At the desk · ' : '') +
					(d.categories ? `${d.categories.length} of ${CATEGORIES.length} kinds` : 'Every kind')}
				small
			>
				<span class="text-sm {d.last_failure_at ? 'text-destructive' : 'text-muted-foreground'}">
					{d.last_failure_at
						? `failed ${fmtDuration(live.now - d.last_failure_at)} ago: ${d.last_failure}`
						: d.last_success_at
							? `sent ${fmtDuration(live.now - d.last_success_at)} ago`
							: 'nothing sent yet'}
				</span>
			</SettingRow>
		{/each}
	</SettingsGroup>
{/if}
