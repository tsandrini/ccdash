<script lang="ts">
	// Settings › Knowledge: how the hub treats the workspaces' memories and
	// what it tells a starting session. Shared.
	import SettingsGroup from './kit/SettingsGroup.svelte';
	import SharedSetting from './kit/SharedSetting.svelte';
</script>

<SettingsGroup title="Sessions" where="shared">
	<SharedSetting key="knowledge.worktrees" />
</SettingsGroup>

<SettingsGroup title="Memories" where="shared">
	{#snippet description()}
		A stale memory is marked for a look and left out of what a starting session is given. The daily
		pass that marks them is the hub's (<code class="font-mono">knowledge.reflect</code>).
	{/snippet}
	<SharedSetting key="knowledge.stale_unverified_days" />
	<SharedSetting key="knowledge.stale_unrecalled_days" />
</SettingsGroup>
