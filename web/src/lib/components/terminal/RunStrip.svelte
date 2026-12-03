<script lang="ts">
	// The commands waiting for a shell, above its terminal: the next one
	// is placed at the prompt unsent, to be read, changed and sent with
	// Enter, or skipped. The first goes there by itself once the shell is
	// ready; nothing is ever sent.
	import { untrack } from 'svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import type { Queue } from '#lib/run.svelte.js';
	import type TerminalView from './TerminalView.svelte';

	let {
		queue,
		view,
		ready,
		fresh = false
	}: {
		queue: Queue;
		/** The terminal the commands go to; none while there is no shell. */
		view: TerminalView | undefined;
		/** Its shell takes keys now. */
		ready: boolean;
		/** The shell just started: its prompt takes a moment to be drawn. */
		fresh?: boolean;
	} = $props();

	const PROMPT_MS = 500;

	/** A command was not placed: a program has the shell's whole screen. */
	let busy = $state(false);
	const waiting = $derived(queue.left);

	/** Places the next waiting command at the shell's prompt. */
	function place() {
		const command = queue.left[0];
		if (!view || !ready || command === undefined) return;
		busy = !view.place(command);
		if (!busy) queue.take();
	}

	// The first command of a Run lands at the prompt once the shell is ready.
	$effect(() => {
		if (!queue.owed || !view || !ready) return;
		untrack(() => {
			queue.owed = false;
			setTimeout(place, fresh ? PROMPT_MS : 0);
		});
	});
</script>

{#if waiting.length}
	<div
		class="flex flex-wrap items-center gap-2 rounded-md border border-primary/30 bg-primary/5 px-2.5 py-1.5 text-xs"
		data-testid="run-strip"
	>
		<span class="font-medium whitespace-nowrap">
			Next of {waiting.length}
		</span>
		<code class="min-w-0 flex-1 truncate font-mono" title={waiting[0]}
			>{waiting[0].split('\n')[0]}{waiting[0].includes('\n') ? ' …' : ''}</code
		>
		<Button
			size="xs"
			disabled={!view || !ready}
			title="Puts it at the prompt, unsent: change it or press Enter"
			data-testid="run-place"
			onclick={place}>Place at the prompt</Button
		>
		<Button variant="ghost" size="xs" onclick={() => queue.take()}>Skip</Button>
		<Button variant="ghost" size="xs" onclick={() => queue.clear()}>Clear</Button>
		{#if busy}
			<span class="basis-full text-muted-foreground" role="status" data-testid="run-busy">
				A program has this shell's screen. Leave it first, or start a new shell.
			</span>
		{/if}
	</div>
{/if}
