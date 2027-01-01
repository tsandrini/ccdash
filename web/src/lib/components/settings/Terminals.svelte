<script lang="ts">
	// Settings › Terminals: how the shells the machines keep are treated.
	// Shared.
	import SettingsGroup from './kit/SettingsGroup.svelte';
	import SharedSetting from './kit/SharedSetting.svelte';
</script>

<SettingsGroup id="terminals-idle" title="Idle shells" where="shared">
	{#snippet description()}
		A shell is idle while no command runs in it, and its time starts anew with everything typed or
		printed there. <a class="underline underline-offset-2" href="/terminals">Terminals</a> shows which
		are, and when each one ends.
	{/snippet}
	<SharedSetting key="terminals.idle_hours" />
</SettingsGroup>
