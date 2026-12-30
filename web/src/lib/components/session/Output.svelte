<script lang="ts">
	// What a step printed: coloured by what a line is, wrapped to the width,
	// without a window of its own. A long one shows its beginning and its
	// end; the middle opens on a click.
	import ChevronsUpDownIcon from '@lucide/svelte/icons/chevrons-up-down';
	import { highlight } from '#lib/highlight.js';
	import {
		isProse,
		langOf,
		lineTone,
		pieces,
		plainText,
		shape,
		unnumbered,
		type LineTone,
		type Tool
	} from '#lib/outcome.js';
	import { find } from '#lib/find.svelte.js';
	import { notePanel } from '#lib/notepanel.svelte.js';

	let {
		item,
		workspace = null,
		head = 6,
		tail = 14,
		whole = false
	}: {
		item: Tool;
		workspace?: string | null;
		head?: number;
		tail?: number;
		/** All of it, however long. */
		whole?: boolean;
	} = $props();

	/** More lines than these are never drawn at once. */
	const MOST = 4000;
	const COLOR: Record<LineTone, string> = {
		good: 'text-your-turn',
		bad: 'text-critical',
		warn: 'text-warning',
		dim: 'text-muted-foreground/70',
		head: 'font-semibold text-foreground',
		add: 'bg-your-turn/10 text-foreground',
		del: 'bg-critical/10 text-foreground',
		hunk: 'text-task',
		'': ''
	};

	const as = $derived(shape(item));
	const prose = $derived(isProse(item) && as === 'lines');
	const text = $derived.by(() => {
		const raw = plainText(item.output ?? '').replace(/\s+$/, '');
		return as === 'json'
			? JSON.stringify(JSON.parse(raw), null, 2)
			: item.name === 'Read'
				? unnumbered(raw)
				: raw;
	});
	const all = $derived(text.split('\n'));
	let opened = $state(false);
	const folded = $derived(
		!whole && !opened && find.item !== item.id && all.length > head + tail + 6
	);
	const parts = $derived(
		folded ? [all.slice(0, head), all.slice(all.length - tail)] : [all.slice(0, MOST)]
	);
	let coloured = $state<(string | null)[]>([]);
	$effect(() => {
		coloured = [];
		if (as !== 'json' && as !== 'code') return;
		const lang = as === 'json' ? 'json' : langOf(item);
		let stale = false;
		// NOTE: each end on its own: a file cut in the middle colours as well as a whole one
		Promise.all(parts.map((rows) => highlight(rows.join('\n'), lang))).then(
			(html) => !stale && (coloured = html)
		);
		return () => (stale = true);
	});
</script>

{#snippet lines(rows: string[])}
	{#each rows as line, i (i)}
		{@const tone = lineTone(line, as)}
		<span class="block min-h-[1.45em] px-3 {COLOR[tone]}"
			>{#each pieces(prose ? line.replace(/^#+ /, '') : line, prose) as p, k (k)}{#if p.note && workspace}<button
						type="button"
						class="cursor-pointer text-task underline decoration-task/40 underline-offset-2 hover:decoration-task"
						onclick={() => notePanel.show(workspace, p.note!)}>{p.text}</button
					>{:else if p.url}<a
						class="underline decoration-foreground/30 underline-offset-2"
						href={p.url}
						target="_blank"
						rel="noopener noreferrer">{p.text}</a
					>{:else if p.code}<code class="rounded bg-foreground/[0.07] px-1 font-mono text-[0.9em]"
						>{p.text}</code
					>{:else if p.bold}<strong class="font-semibold text-foreground">{p.text}</strong
					>{:else if p.path}<span class="text-foreground">{p.text}</span
					>{:else}{p.text}{/if}{/each}</span
		>
	{/each}
{/snippet}

{#snippet end(i: number)}
	{#if coloured[i]}
		<!-- eslint-disable-next-line svelte/no-at-html-tags -->
		<code class="block px-3">{@html coloured[i]}</code>
	{:else}
		{@render lines(parts[i] ?? [])}
	{/if}
{/snippet}

<div
	class="break-words whitespace-pre-wrap text-foreground/80 {prose
		? 'text-[0.8125rem] leading-relaxed'
		: 'font-mono text-[0.78rem] leading-[1.45]'}"
	data-testid="output"
>
	{@render end(0)}
	{#if folded}
		<button
			type="button"
			class="my-1 flex w-full items-center gap-2 bg-foreground/[0.04] px-3 py-1 font-sans text-xs text-muted-foreground hover:bg-foreground/[0.08] hover:text-foreground"
			onclick={() => (opened = true)}
		>
			<ChevronsUpDownIcon class="size-3.5" />
			{(all.length - head - tail).toLocaleString('en-US')} more lines
		</button>
		{@render end(1)}
	{:else if all.length > MOST}
		<p class="px-3 pt-2 font-sans text-xs">The first {MOST} lines of {all.length}.</p>
	{/if}
</div>
