<script lang="ts">
	// What a background task or a subagent told Claude (a task notification,
	// a subagent's report or message). By the layout it is a quiet line that
	// opens to what was run or reported, the same as a divider in the chat,
	// a line only when there is something to know, or a card in its own
	// colour with everything in it.
	import BellIcon from '@lucide/svelte/icons/bell';
	import BotIcon from '@lucide/svelte/icons/bot';
	import CornerLeftUpIcon from '@lucide/svelte/icons/corner-left-up';
	import EyeIcon from '@lucide/svelte/icons/eye';
	import PlugIcon from '@lucide/svelte/icons/plug';
	import TerminalIcon from '@lucide/svelte/icons/terminal';
	import WorkflowIcon from '@lucide/svelte/icons/workflow';
	import type { Component } from 'svelte';
	import type { Item } from '#lib/api/types.js';
	import { find } from '#lib/find.svelte.js';
	import { fmtDuration, fmtStamp, fmtTime, known, plural } from '#lib/format.js';
	import { layout } from '#lib/layout.svelte.js';
	import type { Notice } from '#lib/session.js';
	import { ending } from '#lib/ended.js';
	import { cn } from '#lib/utils.js';
	import Command from './dock/Command.svelte';
	import Prose from './Prose.svelte';

	let {
		notice: t,
		at,
		began
	}: {
		notice: Notice;
		at: number;
		/** The step that started the command, when it is loaded. */
		began?: Extract<Item, { kind: 'tool' }>;
	} = $props();

	const ICONS: Record<string, Component> = {
		agent: BotIcon,
		shell: TerminalIcon,
		monitor: EyeIcon,
		mcp: PlugIcon,
		workflow: WorkflowIcon
	};
	const TONE = { plain: '', warn: 'text-warning', bad: 'text-critical' };
	const Icon = $derived(ICONS[t.source] ?? BellIcon);
	const outcome = $derived(
		t.status === 'failed' || t.status === 'killed'
			? 'text-critical'
			: t.status === 'stopped'
				? 'text-warning'
				: 'text-muted-foreground'
	);
	const usage = $derived(
		[known(t.tools) ? plural(t.tools, 'tool call') : null, known(t.ms) ? fmtDuration(t.ms) : null]
			.filter(Boolean)
			.join(' · ')
	);

	const how = $derived(layout.now.told);
	const end = $derived(ending(t.status, t.outcome));
	const took = $derived(t.ms ?? (began ? at - began.at : null));
	const holds = $derived(Boolean(t.html || t.event || end.why || began?.command || began?.summary));
	/** What the line has room for beside its words. */
	const more = $derived(t.event ?? end.why);
	let open = $state(false);
</script>

{#snippet words()}
	<Icon class={cn('mr-0.5 size-3.5 shrink-0', TONE[end.tone])} aria-hidden="true" />
	<span class="sr-only">{t.label}:</span>
	{#if t.name}<span class="min-w-0 truncate">{t.name}</span>{/if}
	{#if end.text}
		<span class={cn('min-w-0', t.name ? 'shrink-0' : 'truncate', TONE[end.tone] || 'opacity-75')}
			>{end.text}{took !== null && took >= 1000 ? ` after ${fmtDuration(took)}` : ''}</span
		>
	{/if}
	{#if more && !open}<span class="min-w-0 flex-1 truncate font-mono text-[0.75rem] opacity-75"
			>{more}</span
		>{/if}
{/snippet}

{#snippet inside()}
	{#if more}
		<p class="px-3 font-mono text-xs break-words whitespace-pre-wrap">{more}</p>
	{/if}
	{#if t.html}<div class="px-3"><Prose html={t.html} clamp /></div>{/if}
	{#if began}
		<div class="px-3">
			<Command code={began.command ?? began.summary} lang="bash" run />
		</div>
		<div class="mt-1.5 flex items-center pl-2 text-xs text-muted-foreground">
			<button
				type="button"
				class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 hover:bg-foreground/[0.06] hover:text-foreground"
				title="To where it was started"
				onclick={() => find.step(began.id)}
				><CornerLeftUpIcon class="size-3" /> Started {fmtTime(began.at)}</button
			>
		</div>
	{/if}
{/snippet}

{#if how === 'classic'}
	<div class="flex flex-col items-start gap-1" data-testid="task-note">
		<span class="flex items-center gap-1 text-xs text-muted-foreground">
			<Icon class="size-3.5 text-task" />
			<span class="font-medium">{t.label}</span>
			· {fmtStamp(at)}
		</span>
		<div
			class="flex max-w-[90%] min-w-0 flex-col gap-1 rounded-lg border border-task/40 bg-task/10 px-3 py-2 text-sm"
		>
			<p class="flex flex-wrap items-baseline gap-x-2 break-words">
				{#if t.name}
					<strong>{t.name}</strong>
					{#if t.outcome}<span class={outcome}>{t.outcome}</span>{/if}
				{:else}
					<span class={outcome}>{t.outcome}</span>
				{/if}
				{#if usage}<span class="text-xs text-muted-foreground">{usage}</span>{/if}
			</p>
			{#if t.event}
				<p class="font-mono text-xs break-words whitespace-pre-wrap">{t.event}</p>
			{/if}
			{#if t.html}<Prose html={t.html} clamp />{/if}
		</div>
	</div>
{:else if how !== 'failed' || end.tone !== 'plain' || t.html || t.event}
	<div class="-mx-2 text-sm" data-testid="task-note">
		<button
			type="button"
			class={cn(
				'flex w-full min-w-0 items-center gap-1.5 rounded-md px-2 py-1 text-left text-muted-foreground',
				how === 'seam' ? 'text-xs' : 'text-[0.8125rem]',
				holds && 'hover:bg-foreground/[0.05] hover:text-foreground'
			)}
			disabled={!holds}
			aria-expanded={holds ? open : undefined}
			title={fmtStamp(at)}
			onclick={() => (open = !open)}
		>
			{#if how === 'seam'}
				<span class="h-px min-w-4 flex-1 bg-border"></span>
				{@render words()}
				<time class="shrink-0 tabular-nums opacity-75">{fmtTime(at)}</time>
				<span class="h-px min-w-4 flex-1 bg-border"></span>
			{:else}
				{@render words()}
				<time class="ml-auto shrink-0 pl-2 text-xs tabular-nums">{fmtTime(at)}</time>
			{/if}
		</button>
		{#if open}
			<div class="ml-[0.9rem] border-l-2 border-foreground/10 pt-1 pb-2 pl-1">
				{@render inside()}
			</div>
		{/if}
	</div>
{/if}
