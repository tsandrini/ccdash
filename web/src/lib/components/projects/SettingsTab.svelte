<script lang="ts">
	// A workspace's or a project's own settings: what is about the sessions
	// working there. Each is as the place above has it until it is set
	// here; the rows and groups are the Settings pages' own kit.
	import { untrack } from 'svelte';
	import { providePlace } from '#lib/components/settings/kit/place.js';
	import SettingsGroup from '#lib/components/settings/kit/SettingsGroup.svelte';
	import SharedSetting from '#lib/components/settings/kit/SharedSetting.svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { SettingsOfPlace } from '#lib/settings.svelte.js';

	let { ws, project }: { ws: string; project: string | null } = $props();

	const place = $derived(new SettingsOfPlace(ws, project));
	providePlace(() => place);
	$effect(() => {
		// NOTE: read again whenever the hub says a setting changed, here or on another device
		void live.settings;
		const at = place;
		untrack(() => void at.load());
	});
</script>

<div class="flex max-w-3xl flex-col gap-6" data-testid="place-settings">
	<p class="text-sm text-muted-foreground">
		What sessions working in
		<span class="font-medium text-foreground">{project ?? ws}</span>
		go by. Each setting is as {project ? 'the workspace or ' : ''}<a
			class="underline underline-offset-2"
			href="/settings">everywhere</a
		>
		has it until it is changed here, which sets it for this {project ? 'project' : 'workspace'} only;
		Reset gives it back.
	</p>

	{#if place.unread}
		<p class="text-sm text-critical" role="alert" data-testid="place-settings-unread">
			These settings could not be read ({place.unread}): what is shown is as everywhere has it.
		</p>
	{/if}

	{#if project}
		<SettingsGroup id="place-private" title="Private" where="shared">
			{#snippet description()}
				A private project stays out of other projects' sessions: they never find its notes, hear of
				its sessions or reach them with a message. A device shows it only when it shows private
				projects (<a class="underline underline-offset-2" href="/settings/devices#device.private"
					>Settings › Devices</a
				>), or for a few minutes after Shift P. This keeps ccdash's own channels closed; every
				session still runs as you and can read the files.
			{/snippet}
			<SharedSetting key="private.project" />
		</SettingsGroup>
	{/if}

	<SettingsGroup id="place-sessions" title="Starting sessions" where="shared">
		<SharedSetting key="knowledge.worktrees" />
	</SettingsGroup>

	<SettingsGroup id="place-notify" title="Notifications" where="shared">
		{#snippet description()}
			Which events of the sessions here notify. The waits, and which devices are notified, are under
			<a class="underline underline-offset-2" href="/settings/notifications"
				>Settings › Notifications</a
			>.
		{/snippet}
		<SharedSetting key="notify.permissions" />
		<SharedSetting key="notify.questions" />
		<SharedSetting key="notify.plans" />
		<SharedSetting key="notify.turns" />
	</SettingsGroup>
</div>
