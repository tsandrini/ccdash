<script lang="ts">
	// Settings › Knowledge: what the hub tells a starting session, and how
	// it treats memories nobody looked at for a while. Shared.
	import SettingsGroup from './kit/SettingsGroup.svelte';
	import SharedSetting from './kit/SharedSetting.svelte';
</script>

<SettingsGroup id="knowledge-sessions" title="Starting sessions" where="shared">
	<SharedSetting key="knowledge.worktrees" />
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
