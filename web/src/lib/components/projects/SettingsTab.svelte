<script lang="ts">
	// A workspace's or a project's own settings, both in three parts: what it
	// is, what the sessions in it go by (each as the place above has it
	// until it is set here), and the danger zone. The rows and groups are the
	// Settings pages' own kit.
	import { needs } from '#lib/access.svelte.js';
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { providePlace } from '#lib/components/settings/kit/place.js';
	import SettingsGroup from '#lib/components/settings/kit/SettingsGroup.svelte';
	import SharedSetting from '#lib/components/settings/kit/SharedSetting.svelte';
	import SettingRow from '#lib/components/settings/kit/SettingRow.svelte';
	import ProjectMachines from './ProjectMachines.svelte';
	import RemoveProjectDialog from './RemoveProjectDialog.svelte';
	import RenameProjectDialog from './RenameProjectDialog.svelte';
	import SettingsPart from '#lib/components/settings/kit/SettingsPart.svelte';
	import WorkspaceDanger from '#lib/components/workspaces/WorkspaceDanger.svelte';
	import WorkspaceIdentity from '#lib/components/workspaces/WorkspaceIdentity.svelte';
	import { projectHref } from '#lib/notes.js';
	import { live } from '#lib/live/store.svelte.js';
	import { privacy } from '#lib/private.svelte.js';
	import { SettingsOfPlace } from '#lib/settings.svelte.js';

	let { ws, project }: { ws: string; project: string | null } = $props();

	const place = $derived(new SettingsOfPlace(ws, project));
	/** Asking before a project goes out of this device's sight. */
	let confirming = $state(false);
	let removing = $state(false);
	let renaming = $state(false);
	let making = $state(false);

	/** The private switch: a device that does not show private projects
	 * loses the project with it, so it asks first and goes to the overview. */
	function setPrivate(on: boolean) {
		if (on && !privacy.shown) confirming = true;
		else void place.set('private.project', on);
	}

	async function makePrivate() {
		making = true;
		const done = await place.set('private.project', true);
		making = false;
		confirming = false;
		if (done) {
			await privacy.load();
			await goto('/projects');
		}
	}
	providePlace(() => place);
	$effect(() => {
		// NOTE: read again whenever the hub says a setting changed, here or on another device
		void live.settings;
		const at = place;
		untrack(() => void at.load());
	});
</script>

<div class="flex max-w-3xl flex-col gap-8" data-testid="place-settings">
	{#if place.unread}
		<p class="text-sm text-critical" role="alert" data-testid="place-settings-unread">
			These settings could not be read ({place.unread}): what is shown is as everywhere has it.
		</p>
	{/if}

	{#if project}
		<SettingsPart title="This project" id="project">
			{#snippet description()}
				<span class="font-medium text-foreground">{project}</span>, a project of the workspace
				<a class="underline underline-offset-2" href={projectHref(ws)}>{live.wsName(ws)}</a>.
			{/snippet}
			<SettingsGroup id="place-project" title="Name and directory">
				<SettingRow
					id="project.rename"
					label="Name"
					help="Renaming moves its directory on every machine and everything ccdash keeps under its name."
				>
					<span class="flex items-center gap-2">
						<span class="font-mono text-sm">{project}</span>
						<Button
							variant="outline"
							size="sm"
							needs="projects:manage"
							onclick={() => (renaming = true)}>Rename…</Button
						>
					</span>
				</SettingRow>
			</SettingsGroup>
			<SettingsGroup id="place-machines" title="On your machines">
				<ProjectMachines {ws} {project} />
			</SettingsGroup>
			<SettingsGroup id="place-private" title="Private" where="shared">
				{#snippet description()}
					A private project stays out of other projects' sessions: they never find its notes, hear
					of its sessions or reach them with a message. A device shows it only when it shows private
					projects (<a class="underline underline-offset-2" href="/settings/devices#device.private"
						>Settings › Devices</a
					>), or for a few minutes after Shift p. This keeps ccdash's own channels closed; every
					session still runs as you and can read the files.
				{/snippet}
				<SharedSetting key="private.project">
					<Switch
						bind:checked={() => place.get<boolean>('private.project') === true, setPrivate}
						aria-label="Private project"
						{...needs('settings:write')}
					/>
				</SharedSetting>
			</SettingsGroup>
		</SettingsPart>
	{:else}
		<WorkspaceIdentity {ws} />
	{/if}

	<SettingsPart
		title={project ? 'Sessions in this project' : 'Sessions in all of its projects'}
		id="sessions"
	>
		{#snippet description()}
			{#if project}
				Each setting is as the workspace
				<a class="underline underline-offset-2" href="{projectHref(ws)}?tab=settings"
					>{live.wsName(ws)}</a
				>
				or
				<a class="underline underline-offset-2" href="/settings">everywhere</a> has it, until you change
				it here for this project only. Reset gives it back.
			{:else}
				What every project of {live.wsName(ws)} goes by, unless it has its own value: then the project
				is named under the setting. Each is as
				<a class="underline underline-offset-2" href="/settings">everywhere</a> has it until you change
				it here. Reset gives it back.
			{/if}
		{/snippet}
		<SettingsGroup id="place-sessions" title="Starting sessions" where="shared">
			<SharedSetting key="knowledge.worktrees" />
		</SettingsGroup>
		{#if live.hub?.features.attachments}
			<SettingsGroup id="place-files" title="Files" where="shared">
				<SharedSetting key="attachments.claude_pictures" />
			</SettingsGroup>
		{/if}
		{#if !project}
			<SettingsGroup id="place-projects" title="New projects" where="shared">
				<SharedSetting key="projects.claude_adds" />
			</SettingsGroup>
		{/if}
		<SettingsGroup id="place-notify" title="Notifications" where="shared">
			{#snippet description()}
				Which events of the sessions here notify. The waits, and which devices are notified, are
				under
				<a class="underline underline-offset-2" href="/settings/notifications"
					>Settings › Notifications</a
				>.
			{/snippet}
			<SharedSetting key="notify.permissions" />
			<SharedSetting key="notify.questions" />
			<SharedSetting key="notify.plans" />
			<SharedSetting key="notify.turns" />
		</SettingsGroup>
	</SettingsPart>

	{#if project}
		<SettingsPart title="Danger zone" id="danger" danger>
			<SettingsGroup id="place-danger" title="Remove">
				<SettingRow
					id="project.remove"
					label="Remove this project"
					help="Its notes archived, moved or deleted; its directory kept, deleted on one machine or everywhere. Each step is shown before anything happens."
				>
					<Button
						variant="destructive"
						size="sm"
						needs="projects:manage"
						onclick={() => (removing = true)}>Remove…</Button
					>
				</SettingRow>
			</SettingsGroup>
		</SettingsPart>
		<RenameProjectDialog bind:open={renaming} {ws} {project} />
		<RemoveProjectDialog bind:open={removing} {ws} {project} />
	{:else}
		<WorkspaceDanger {ws} />
	{/if}
</div>

<Dialog.Root bind:open={confirming}>
	<Dialog.Content class="sm:max-w-md" data-testid="private-confirm">
		<Dialog.Header>
			<Dialog.Title>Make {project} private?</Dialog.Title>
			<Dialog.Description>
				This device does not show private projects, so {project} leaves this page and the Projects list
				once it is private; you go back to the overview. To see it again, press
				<kbd class="rounded border px-1 font-mono text-xs">Shift p</kbd> (it shows private projects for
				10 minutes), or turn them on for this device under Settings › Devices.
			</Dialog.Description>
		</Dialog.Header>
		<Dialog.Footer>
			<Button variant="outline" onclick={() => (confirming = false)}>Cancel</Button>
			<Button disabled={making} needs="settings:write" onclick={makePrivate}>Make it private</Button
			>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
