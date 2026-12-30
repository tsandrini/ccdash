<script lang="ts">
	// A setting's identifier beside its name: its key in the settings, or
	// the key in a daemon's file. A click copies it.
	import CopyButton from '#lib/components/app/CopyButton.svelte';

	let { name }: { name: string } = $props();
</script>

<CopyButton
	text={name}
	label={name}
	variant="ghost"
	title="Its identifier: click to copy"
	class="h-auto max-w-full p-0 text-left font-mono text-[0.7rem] font-normal break-all whitespace-normal text-muted-foreground hover:bg-transparent dark:hover:bg-transparent [&>svg]:order-last [&>svg]:opacity-0 hover:[&>svg]:opacity-100 data-[copied]:[&>svg]:opacity-100"
	data-testid="setting-name"
/>
