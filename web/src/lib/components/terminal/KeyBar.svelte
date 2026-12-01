<script lang="ts">
	// The keys a phone's keyboard lacks, under the terminal: Esc, Tab, a
	// Ctrl that holds for the next key, the arrows, the two characters
	// shells live on, and Paste. Pressing one does not take the focus from
	// the terminal, so the soft keyboard stays up.
	import { cn } from '#lib/utils.js';

	let {
		ctrl,
		onkey,
		onctrl,
		onpaste
	}: {
		/** Ctrl is held for the next key. */
		ctrl: boolean;
		/** A key was pressed: the bytes it sends. */
		onkey: (bytes: string) => void;
		onctrl: () => void;
		onpaste: () => void;
	} = $props();

	const KEYS: [string, string][] = [
		['Esc', '\x1b'],
		['Tab', '\t'],
		['^C', '\x03'],
		['←', '\x1b[D'],
		['↓', '\x1b[B'],
		['↑', '\x1b[A'],
		['→', '\x1b[C'],
		['|', '|'],
		['~', '~'],
		['/', '/'],
		['-', '-']
	];
	const BUTTON =
		'h-8 min-w-9 shrink-0 rounded-md border bg-background px-2 font-mono text-xs active:bg-accent';
</script>

<div
	class="flex gap-1 overflow-x-auto pt-1"
	role="toolbar"
	aria-label="Terminal keys"
	data-testid="terminal-keys"
>
	<button
		type="button"
		class={cn(BUTTON, ctrl && 'border-primary bg-primary text-primary-foreground')}
		aria-pressed={ctrl}
		onpointerdown={(e) => e.preventDefault()}
		onclick={onctrl}>Ctrl</button
	>
	{#each KEYS as [name, bytes] (name)}
		<button
			type="button"
			class={BUTTON}
			onpointerdown={(e) => e.preventDefault()}
			onclick={() => onkey(bytes)}>{name}</button
		>
	{/each}
	<button type="button" class={BUTTON} onpointerdown={(e) => e.preventDefault()} onclick={onpaste}
		>Paste</button
	>
</div>
