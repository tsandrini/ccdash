<script lang="ts">
	// A command, or what a tool was asked: wrapped, in colour, with its
	// buttons beside it, never over it.
	import PlayIcon from '@lucide/svelte/icons/play';
	import CopyButton from '#lib/components/app/CopyButton.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { highlight } from '#lib/highlight.js';
	import { useRunner } from '#lib/run.svelte.js';

	let {
		code,
		lang = 'bash',
		run = false,
		lines = 14,
		buttons = true
	}: {
		code: string;
		lang?: string | null;
		run?: boolean;
		lines?: number;
		buttons?: boolean;
	} = $props();

	const runner = useRunner();
	const text = $derived.by(() => {
		if (lang !== 'json') return code.trimEnd();
		try {
			return JSON.stringify(JSON.parse(code), null, 2);
		} catch {
			return code;
		}
	});
	/** What a plugin's tool was asked, field by field. */
	const fields = $derived.by((): [string, string][] | null => {
		if (lang !== 'json') return null;
		try {
			const asked = JSON.parse(code);
			return Object.entries(asked).map(([k, v]) => [
				k,
				typeof v === 'string' ? v : JSON.stringify(v)
			]);
		} catch {
			return null;
		}
	});
	let html = $state<string | null>(null);
	let all = $state(false);
	const long = $derived(!fields && text.split('\n').length > lines + 4);
	$effect(() => {
		let stale = false;
		html = null;
		highlight(text, lang).then((h) => !stale && (html = h));
		return () => (stale = true);
	});
</script>

{#snippet marked(html: string)}
	<!-- eslint-disable-next-line svelte/no-at-html-tags -- highlight.js escapes what it marks -->
	{@html html}
{/snippet}

<div class="group/command flex min-w-0 items-start gap-1">
	<div class="min-w-0 flex-1">
		{#if fields}
			<dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-[0.8125rem]">
				{#each fields as [name, value] (name)}
					<dt class="text-muted-foreground">{name}</dt>
					<dd class="line-clamp-6 break-words whitespace-pre-wrap">{value}</dd>
				{/each}
			</dl>
		{:else}
			<pre
				class="overflow-hidden font-mono text-[0.78rem] leading-[1.45] break-words whitespace-pre-wrap"
				style:max-height={long && !all
					? `${lines * 1.45}em`
					: undefined}>{#if html !== null}{@render marked(html)}{:else}{text}{/if}</pre>
		{/if}
		{#if long}<button
				type="button"
				class="mt-0.5 text-xs text-muted-foreground hover:text-foreground"
				onclick={() => (all = !all)}>{all ? 'Less' : `All ${text.split('\n').length} lines`}</button
			>{/if}
	</div>
	{#if buttons}<span
			class="-my-0.5 flex shrink-0 opacity-0 group-focus-within/command:opacity-100 group-hover/command:opacity-100 has-[[data-copied]]:opacity-100 max-sm:opacity-100"
		>
			{#if run && runner?.able()}
				<Button
					variant="ghost"
					size="icon-xs"
					aria-label="Place it in a terminal"
					title="Place it in a terminal"
					onclick={() => runner.run([code])}><PlayIcon /></Button
				>
			{/if}
			<CopyButton {text} />
		</span>{/if}
</div>
