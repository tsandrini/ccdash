<script lang="ts">
	// The idle timeout of a shell that runs, set as it is picked.
	import { Unauthorized } from '#lib/api/client.js';
	import { setTerminalTimeout } from '#lib/api/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { whyNoTimeout, type ShellRef } from '#lib/shell-menu.svelte.js';
	import { told } from '#lib/told.svelte.js';
	import { cn } from '#lib/utils.js';
	import TimeoutPick from './TimeoutPick.svelte';

	let { shell, class: className = '' }: { shell: ShellRef; class?: string } = $props();

	const kept = $derived(shell.kept?.timeout_mins ?? null);
	/** Picked here and not reported by the machine yet. */
	let asked = $state.raw<{ mins: number | null } | null>(null);
	const off = $derived(whyNoTimeout(shell));

	$effect(() => {
		if (asked && asked.mins === kept) asked = null;
	});

	async function set(mins: number | null) {
		if (!shell.id) return;
		const mine = (asked = { mins });
		try {
			await setTerminalTimeout(shell.id, shell.host, mins);
		} catch (e) {
			if (asked === mine) asked = null;
			if (e instanceof Unauthorized) live.needToken = true;
			else told.say(`${shell.name}: ${(e as Error).message}`, true);
		}
	}
</script>

<span class="inline-flex min-w-0" title={off} data-testid="idle-timeout">
	<TimeoutPick
		bind:value={() => (asked ? asked.mins : kept), set}
		disabled={off !== undefined}
		class={cn('h-6 w-auto gap-1 rounded-md px-1.5 text-xs', className)}
	/>
</span>
