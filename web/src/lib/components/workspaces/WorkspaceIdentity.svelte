<script lang="ts">
	// What a workspace is, in its Settings tab: its name, its identifier and
	// the machines it is on.
	import SettingRow from '#lib/components/settings/kit/SettingRow.svelte';
	import SettingsGroup from '#lib/components/settings/kit/SettingsGroup.svelte';
	import SettingsPart from '#lib/components/settings/kit/SettingsPart.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let { ws }: { ws: string } = $props();

	const on = $derived(
		(workspaces.get(ws)?.machines ?? []).filter((m) => m.state === 'in_use').map((m) => m.host)
	);
</script>

<SettingsPart title="This workspace" id="workspace">
	{#snippet description()}
		<span class="font-medium text-foreground">{live.wsName(ws)}</span>, the directory that holds the
		projects.
	{/snippet}
	<SettingsGroup id="place-workspace" title="Name and machines">
		<SettingRow id="workspace.rename" label="Name" help="What it is called in ccdash; any text.">
			<span class="flex min-w-0 items-center gap-2">
				<span class="truncate text-sm">{live.wsName(ws)}</span>
				<Button
					variant="outline"
					size="sm"
					{...workspaces.off}
					onclick={() => workspaces.ask('rename', ws)}>Rename…</Button
				>
			</span>
		</SettingRow>
		<SettingRow
			id="workspace.identifier"
			label="Identifier"
			help="Its directory's name on every machine; links and Claude use it. It never changes."
		>
			<span class="font-mono text-sm">{ws}</span>
		</SettingRow>
		<SettingRow
			id="workspace.machines"
			label="On your machines"
			help="Where it is on each machine."
		>
			<span class="flex min-w-0 items-center gap-2">
				<span class="truncate text-sm text-muted-foreground"
					>{on.length ? `on ${on.join(' and ')}` : 'on none'}</span
				>
				<Button variant="outline" size="sm" href="/workspaces#{ws}">Manage</Button>
			</span>
		</SettingRow>
	</SettingsGroup>
</SettingsPart>
