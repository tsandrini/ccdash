<script lang="ts">
	// Settings › Knowledge: what the hub tells a starting session, whether
	// a session makes a directory a project by itself, and how the hub
	// treats memories nobody looked at for a while. Shared.
	import SettingsGroup from './kit/SettingsGroup.svelte';
	import SharedSetting from './kit/SharedSetting.svelte';
</script>

<SettingsGroup id="knowledge-sessions" title="Starting sessions" where="shared">
	<SharedSetting key="knowledge.worktrees" />
</SettingsGroup>

<SettingsGroup id="knowledge-projects" title="Projects" where="shared">
	{#snippet description()}
		A project is a directory of a workspace you made one, on the <a
			class="underline underline-offset-2"
			href="/projects">Projects</a
		> page. Notes, claims and reports are filed under projects only.
	{/snippet}
	<SharedSetting key="projects.claude_adds" />
</SettingsGroup>

<SettingsGroup
	id="knowledge-stale"
	title="Stale memories"
	where="shared"
	master="knowledge.reflect"
>
	<SharedSetting key="knowledge.stale_unverified_days" />
	<SharedSetting key="knowledge.stale_unrecalled_days" />
</SettingsGroup>
