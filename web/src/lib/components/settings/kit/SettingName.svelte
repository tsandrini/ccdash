<script lang="ts">
	// A setting's identifier beside its name: its key in the settings, or
	// the key in a daemon's file. A click copies it.
	import { copyText } from '#lib/utils.js';

	let { name }: { name: string } = $props();

	let copied = $state(false);
	async function copy() {
		copied = (await copyText(name)) === true;
		setTimeout(() => (copied = false), 1200);
	}
</script>

<button
	type="button"
	class="max-w-full rounded font-mono text-[0.7rem] break-all text-muted-foreground hover:text-foreground"
	title="Its identifier: click to copy"
	data-testid="setting-name"
	onclick={copy}>{copied ? 'copied' : name}</button
>
