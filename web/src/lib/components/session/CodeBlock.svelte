<script lang="ts">
	// A block of code: syntax colours (plain until they load, and for what
	// `highlight` does not know), line numbers beside the text, the language,
	// a copy button and one that wraps long lines instead of scrolling them
	// sideways (a setting of the device, flipped from any block). A single
	// line carries the buttons at its end instead of a bar above it. On a
	// session's page a block of shell commands has Run: its commands go to
	// a shell on the session's machine, each placed at the prompt unsent.
	// A block of a text (`guess`) that names no language is one of commands
	// when it reads as one, and is then shown as `sh`; what a tool printed
	// is never guessed at.
	import CheckIcon from '@lucide/svelte/icons/check';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import PlayIcon from '@lucide/svelte/icons/play';
	import TextWrapIcon from '@lucide/svelte/icons/text-wrap';
	import XIcon from '@lucide/svelte/icons/x';
	import { highlight, splitLines } from '#lib/highlight.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import { commandsOf, readsAsCommands, runnable } from '#lib/commands.js';
	import { useRunner } from '#lib/run.svelte.js';
	import { needs } from '#lib/access.svelte.js';
	import { cn, copyText } from '#lib/utils.js';

	let {
		code,
		lang = null,
		guess = false,
		class: className,
		bodyClass
	}: {
		code: string;
		lang?: string | null;
		/** Without a language, take it for commands when it reads as commands. */
		guess?: boolean;
		class?: string;
		bodyClass?: string;
	} = $props();

	const COPIED_MS = 1500;

	const text = $derived(code.replace(/\n$/, ''));
	const lines = $derived(text.split('\n').length);
	const gutter = $derived(Array.from({ length: lines }, (_, i) => i + 1).join('\n'));
	/** The block's language: the one it names, `sh` for commands that name none. */
	const shown = $derived(lang || (guess && readsAsCommands(text) ? 'sh' : null));
	const bar = $derived(lines > 1 && Boolean(shown));
	const wrap = $derived(prefs.codeWrap);
	const runner = useRunner();
	const commands = $derived(runner?.able() && runnable(shown) ? commandsOf(text) : []);

	let coloured = $state<string | null>(null);
	let copied = $state<boolean | null>(null);
	let timer: ReturnType<typeof setTimeout> | undefined;

	$effect(() => {
		let stale = false;
		coloured = null;
		highlight(text, shown).then((html) => {
			if (!stale) coloured = html;
		});
		return () => {
			stale = true;
		};
	});

	/** The code a line at a time, for the wrapped layout: a wrapped line
	 * keeps its number beside its first row. */
	const rows = $derived.by((): { html: string | null; text: string }[] => {
		if (!wrap) return [];
		const plain = text.split('\n');
		const marked = coloured === null ? null : splitLines(coloured);
		// NOTE: markup that does not split into the code's lines is shown plain
		const html = marked?.length === plain.length ? marked : null;
		return plain.map((line, i) => ({ html: html ? html[i] : null, text: line }));
	});

	async function copy() {
		copied = await copyText(text);
		clearTimeout(timer);
		timer = setTimeout(() => (copied = null), COPIED_MS);
	}
</script>

<figure
	class={cn(
		'code-block relative my-2 overflow-hidden rounded-md border bg-muted/60 font-mono text-[0.8rem] leading-[1.45] whitespace-normal',
		className
	)}
>
	{#if bar}
		<figcaption class="border-b bg-muted/60 px-3 py-0.5 text-xs text-muted-foreground">
			{shown}
		</figcaption>
	{/if}
	<!-- NOTE: without a bar the buttons float over the line's end: they bring their own ground -->
	<div
		class="absolute right-1 z-[1] flex items-center gap-0.5 {bar
			? 'top-0'
			: 'top-1 rounded bg-muted px-0.5 py-0.5 shadow-[-6px_0_6px_var(--muted)]'}"
	>
		{#if commands.length}
			<button
				type="button"
				class="inline-flex h-5 items-center gap-1 rounded px-1 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
				title="Opens a shell {runner?.where()} and puts {commands.length === 1
					? 'the command'
					: `the ${commands.length} commands, one at a time,`} at its prompt, unsent"
				data-testid="code-run"
				onclick={() => runner?.run(commands)}
				{...needs('shells:use')}
			>
				<PlayIcon class="size-3" />
				Run
			</button>
		{/if}
		<button
			type="button"
			class={cn(
				'inline-flex size-5 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-accent hover:text-foreground',
				wrap && 'bg-accent text-foreground'
			)}
			aria-label="Wrap long lines"
			aria-pressed={wrap}
			title={wrap ? 'Long lines wrap: click to scroll them instead' : 'Wrap long lines'}
			data-testid="code-wrap"
			onclick={() => prefs.setCodeWrap(!wrap)}
		>
			<TextWrapIcon class="size-3.5" />
		</button>
		<button
			type="button"
			class="inline-flex size-5 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
			aria-label={copied === false ? 'Copying failed' : copied ? 'Copied' : 'Copy'}
			title={copied === false ? 'The browser refused the clipboard' : 'Copy'}
			onclick={copy}
		>
			{#if copied === false}<XIcon class="size-3.5 text-critical" />
			{:else if copied}<CheckIcon class="size-3.5 text-your-turn" />
			{:else}<CopyIcon class="size-3.5" />{/if}
		</button>
	</div>
	{#if wrap}
		<div
			class={cn(
				'code-lines grid overflow-y-auto py-2',
				lines > 1 ? 'grid-cols-[auto_minmax(0,1fr)]' : 'grid-cols-[minmax(0,1fr)]',
				bodyClass
			)}
			data-testid="code-wrapped"
		>
			{#each rows as row, i (i)}
				{#if lines > 1}
					<span
						class="border-r px-2 text-right text-muted-foreground/70 select-none"
						aria-hidden="true">{i + 1}</span
					>
				{/if}
				<!-- eslint-disable svelte/no-at-html-tags -->
				<code class="line pr-24 pl-3"
					>{#if row.html !== null}{@html row.html}{:else}{row.text}{/if}</code
				>
				<!-- eslint-enable svelte/no-at-html-tags -->
			{/each}
		</div>
	{:else}
		<div class={cn('flex overflow-y-auto', bodyClass)}>
			{#if lines > 1}
				<span
					class="shrink-0 border-r px-2 py-2 text-right whitespace-pre text-muted-foreground/70 select-none"
					aria-hidden="true">{gutter}</span
				>
			{/if}
			<!-- eslint-disable svelte/no-at-html-tags -->
			<pre class="min-w-0 flex-1 overflow-x-auto py-2 pr-24 pl-3"><code
					>{#if coloured !== null}{@html coloured}{:else}{text}{/if}</code
				></pre>
			<!-- eslint-enable svelte/no-at-html-tags -->
		</div>
	{/if}
</figure>
