<script lang="ts">
	// Says where a setting lives: shared settings are the same on every
	// device, a device's own stay in its browser, and what runs where is
	// in a daemon's file and only shown here.
	import FileCogIcon from '@lucide/svelte/icons/file-cog';
	import MonitorSmartphoneIcon from '@lucide/svelte/icons/monitor-smartphone';
	import SmartphoneIcon from '@lucide/svelte/icons/smartphone';

	let { where }: { where: 'shared' | 'device' | 'file' } = $props();

	const WORDS = {
		shared: ['Every device', 'Kept on the hub: the same on every device'],
		device: ['This device', 'Kept for this device: other devices have their own'],
		file: [
			'Set in a file',
			"Set in the hub's or a machine's configuration file, with a rebuild: shown here, not changed here"
		]
	} as const;
</script>

<span
	class="inline-flex shrink-0 items-center gap-1 rounded-full border px-1.5 py-px text-[0.7rem] font-normal text-muted-foreground"
	title={WORDS[where][1]}
	data-testid="setting-where"
	data-where={where}
>
	{#if where === 'shared'}
		<MonitorSmartphoneIcon class="size-3" aria-hidden="true" />
	{:else if where === 'device'}
		<SmartphoneIcon class="size-3" aria-hidden="true" />
	{:else}
		<FileCogIcon class="size-3" aria-hidden="true" />
	{/if}
	{WORDS[where][0]}
</span>
