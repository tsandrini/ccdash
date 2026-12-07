<script lang="ts">
	// Says where a setting lives: shared settings are the same on every
	// device, a device's own stay in its browser.
	import MonitorSmartphoneIcon from '@lucide/svelte/icons/monitor-smartphone';
	import SmartphoneIcon from '@lucide/svelte/icons/smartphone';

	let { where }: { where: 'shared' | 'device' } = $props();
</script>

<span
	class="inline-flex shrink-0 items-center gap-1 rounded-full border px-1.5 py-px text-[0.7rem] font-normal text-muted-foreground"
	title={where === 'shared'
		? 'Kept on the hub: the same on every device'
		: 'Kept in this browser: other devices have their own'}
	data-testid="setting-where"
	data-where={where}
>
	{#if where === 'shared'}
		<MonitorSmartphoneIcon class="size-3" aria-hidden="true" /> Every device
	{:else}
		<SmartphoneIcon class="size-3" aria-hidden="true" /> This device
	{/if}
</span>
