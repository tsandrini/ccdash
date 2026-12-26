<script lang="ts">
	// Archiving and deleting a workspace, at the foot of its Settings tab.
	import SettingRow from '#lib/components/settings/kit/SettingRow.svelte';
	import SettingsGroup from '#lib/components/settings/kit/SettingsGroup.svelte';
	import SettingsPart from '#lib/components/settings/kit/SettingsPart.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let { ws }: { ws: string } = $props();
</script>

<SettingsPart title="Danger zone" id="danger" danger>
	<SettingsGroup id="place-danger" title="The whole workspace, with every project in it">
		<SettingRow
			id="workspace.archive"
			label="Archive this workspace"
			help="Out of every list and search, with everything kept. It can be restored."
		>
			<Button
				variant="outline"
				size="sm"
				class="text-destructive"
				{...workspaces.off}
				onclick={() => workspaces.ask('archive', ws)}>Archive…</Button
			>
		</SettingRow>
		<SettingRow
			id="workspace.delete"
			label="Delete this workspace"
			help="Its notes, reports, projects and settings go for good. The directories stay on your machines, for you to clean up."
		>
			<Button
				variant="destructive"
				size="sm"
				{...workspaces.off}
				onclick={() => workspaces.ask('delete', ws)}>Delete…</Button
			>
		</SettingRow>
	</SettingsGroup>
</SettingsPart>
