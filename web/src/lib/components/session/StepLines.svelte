<script lang="ts">
	// A run of steps as quiet lines: what each did and, at its end, what came
	// of it. A click opens the whole thing right below, or beside the chat.
	import CheckIcon from '@lucide/svelte/icons/check';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import HandIcon from '@lucide/svelte/icons/hand';
	import MaximizeIcon from '@lucide/svelte/icons/maximize-2';
	import SquareIcon from '@lucide/svelte/icons/square';
	import SquareCheckIcon from '@lucide/svelte/icons/square-check';
	import type { Item } from '#lib/api/types.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { find } from '#lib/find.svelte.js';
	import { fmtDuration, fmtTime, known, plural, toolName } from '#lib/format.js';
	import { layout } from '#lib/layout.svelte.js';
	import { bare, outcome, plainText, type Tool } from '#lib/outcome.js';
	import { useRunner } from '#lib/run.svelte.js';
	import { dock } from '#lib/dock.svelte.js';
	import { stepMenu } from '#lib/step-menu.js';
	import { ICONS, rows as toRows, summarize, tell } from '#lib/steps.js';
	import type { Ended } from '#lib/ended.js';
	import CopyButton from '#lib/components/app/CopyButton.svelte';
	import { cn } from '#lib/utils.js';
	import Command from './dock/Command.svelte';
	import Output from './Output.svelte';

	let {
		items,
		omitted = 0,
		open = false,
		workspace = null,
		ended
	}: {
		items: Item[];
		omitted?: number;
		open?: boolean;
		workspace?: string | null;
		/** How what a step started in the background ended, by the step's id. */
		ended?: Map<number, Ended>;
	} = $props();

	const VISIBLE = 12;
	const PEEK = 3;
	const runner = useRunner();
	// NOTE: beside the chat needs the dock; with today's tabs it opens in place
	const how = $derived(
		layout.now.steps === 'aside' && layout.now.dock === 'classic' ? 'lines' : layout.now.steps
	);
	const all = $derived(toRows(items));
	let picked = $state<boolean | null>(null);
	let every = $state(false);
	const holds = (id: number | null) => id !== null && items.some((i) => i.id === id);
	const unfolded = $derived(picked ?? (open || holds(find.item) || all.length <= 2));
	const hidden = $derived(every || holds(find.item) ? 0 : Math.max(0, all.length - VISIBLE));
	let opened = $state<Record<number, boolean>>({});
	const isOpen = (t: Tool) => opened[t.id] ?? (find.item === t.id && how !== 'aside');

	const TONE = { good: 'text-your-turn', bad: 'text-critical', plain: 'text-muted-foreground' };
	/** What is worth saying of the run while it is folded. */
	const telling = $derived(
		items
			.filter((i): i is Tool => i.kind === 'tool' && i.name === 'Bash')
			.map((t) => outcome(t))
			.filter((o) => o && o.tone !== 'plain')
			.filter((o, i, all) => all.findIndex((x) => x!.text === o!.text) === i)
			.slice(-2)
	);
	function pick(t: Tool) {
		if (how === 'aside') dock.showStep(dock.step?.id === t.id ? null : t);
		else opened[t.id] = !isOpen(t);
	}
	/** Up and down go through the steps while one is on the dock. */
	function onkeydown(e: KeyboardEvent) {
		if (how !== 'aside' || !['ArrowDown', 'ArrowUp'].includes(e.key)) return;
		const buttons = [...document.querySelectorAll<HTMLElement>('[data-step]')];
		const at = buttons.indexOf(document.activeElement as HTMLElement);
		const next = buttons[at + (e.key === 'ArrowDown' ? 1 : -1)];
		if (at < 0 || !next) return;
		e.preventDefault();
		next.focus();
		next.click();
	}
	const peek = (t: Tool) =>
		plainText(t.output ?? '')
			.trimEnd()
			.split('\n')
			.filter((l) => l.trim())
			.slice(-PEEK);
</script>

{#snippet step(t: Tool, indent = false)}
	{@const told = tell(t)}
	{@const Icon =
		ICONS[
			toRows([t])[0].kind === 'step'
				? (toRows([t])[0] as { family: keyof typeof ICONS }).family
				: 'other'
		]}
	{@const later = ended?.get(t.id)}
	{@const came = outcome(t)}
	{@const on = how === 'aside' ? dock.step?.id === t.id : isOpen(t)}
	<div
		id="it-{t.id}"
		class={cn('rounded-md', on && how !== 'aside' && 'bg-foreground/[0.03]')}
		{@attach contextMenu(() => stepMenu(t, runner))}
	>
		<button
			type="button"
			class={cn(
				'group/step flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1 text-left text-[0.8125rem] hover:bg-foreground/[0.05]',
				indent && 'pl-8',
				on && how === 'aside' && 'bg-sidebar-accent hover:bg-sidebar-accent'
			)}
			aria-expanded={on}
			data-step
			{onkeydown}
			onclick={() => pick(t)}
		>
			<Icon class="size-3.5 shrink-0 {t.ok ? 'text-muted-foreground' : 'text-critical'}" />
			<span class="min-w-0 shrink truncate {t.ok ? '' : 'text-critical'}">
				{#if told.text}{told.text}{/if}
				{#if told.code}<span class="font-mono text-[0.75rem]">{told.code}</span>{/if}
			</span>
			{#if told.detail && how !== 'peek'}
				<span
					class="hidden min-w-0 flex-1 truncate font-mono text-[0.75rem] text-muted-foreground/70 @2xl:block"
					>{bare(told.detail)}</span
				>
			{/if}
			<span class="ml-auto flex shrink-0 items-center gap-2 pl-2 text-xs tabular-nums">
				{#if came}<span class="max-w-28 truncate @2xl:max-w-72 {TONE[came.tone]}">{came.text}</span
					>{/if}
				{#if known(t.ms) && t.ms >= 1000}<span
						class="min-w-10 text-right whitespace-nowrap text-muted-foreground/70"
						>{fmtDuration(t.ms)}</span
					>{:else if later}<span
						class="whitespace-nowrap {later.tone === 'bad'
							? 'text-critical'
							: 'text-muted-foreground/70'}"
						title="In the background: it {later.text} after {fmtDuration(later.took)}"
						>{later.tone === 'bad' ? 'failed · ' : ''}in the background · {fmtDuration(
							later.took
						)}</span
					>{/if}
			</span>
		</button>
		{#if how === 'peek' && !on && t.output && t.name === 'Bash'}
			<button
				type="button"
				tabindex="-1"
				class="ml-[1.4rem] block w-[calc(100%-1.4rem)] cursor-pointer border-l-2 border-foreground/10 py-0.5 pl-2 text-left font-mono text-[0.72rem] leading-[1.4] text-muted-foreground hover:border-foreground/30"
				onclick={() => pick(t)}
			>
				{#each peek(t) as line, i (i)}<span class="block truncate">{line}</span>{/each}
			</button>
		{/if}
		{#if on && how !== 'aside'}
			<div class="ml-[0.9rem] border-l-2 border-foreground/10 pt-1 pb-2 pl-1">
				{#if t.command ?? t.summary}
					<div class="mb-1.5 px-3">
						<Command
							code={t.command ?? t.summary}
							lang={t.name === 'Bash' ? 'bash' : t.command?.startsWith('{') ? 'json' : null}
							run={t.name === 'Bash'}
						/>
					</div>
				{/if}
				{#if t.output}
					<Output item={t} {workspace} />
					<div class="mt-1.5 flex items-center gap-1 pl-2 text-xs text-muted-foreground">
						<CopyButton
							text={() => plainText(t.output ?? '')}
							label="Copy"
							variant="ghost"
							class="font-normal"
						/>
						{#if layout.now.dock !== 'classic'}<button
								type="button"
								class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 hover:bg-foreground/[0.06] hover:text-foreground"
								onclick={() => dock.showStep(t)}
								><MaximizeIcon class="size-3" /> Open beside the chat</button
							>{/if}
						<time class="ml-auto pr-2 tabular-nums">{fmtTime(t.at)}</time>
					</div>
				{:else}
					<p class="px-3 text-xs text-muted-foreground">
						{later
							? `It ran in the background and ${later.text} after ${fmtDuration(later.took)}.`
							: t.name === 'Bash'
								? 'It printed nothing.'
								: 'What it returned was not kept.'}
					</p>
				{/if}
			</div>
		{/if}
	</div>
{/snippet}

<section class="@container -mx-2 text-sm" data-testid="step-lines">
	{#if all.length > 2}
		<button
			type="button"
			class="flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1 text-left text-xs text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground"
			aria-expanded={unfolded}
			onclick={() => (picked = !unfolded)}
		>
			<ChevronRightIcon
				class="size-3.5 shrink-0 transition-transform {unfolded ? 'rotate-90' : ''}"
			/>
			<span class="min-w-0 truncate">{summarize(items, omitted)}</span>
			{#if !unfolded}{#each telling as o, i (i)}<span class="shrink-0 {TONE[o!.tone]}"
						>{o!.text}</span
					>{/each}{/if}
			<time class="ml-auto shrink-0 tabular-nums">{fmtTime(items[0].at)}</time>
		</button>
	{/if}
	{#if unfolded}
		{#if hidden}
			<button
				type="button"
				class="ml-6 px-2 py-0.5 text-xs text-muted-foreground hover:text-foreground"
				onclick={() => (every = true)}>{plural(hidden, 'earlier step')}…</button
			>
		{/if}
		{#each all.slice(hidden) as row (row.key)}
			{#if row.kind === 'other'}
				{@const i = row.item}
				<div
					id="it-{i.id}"
					class="flex items-center gap-2 px-2 py-1 text-[0.8125rem] text-muted-foreground"
				>
					{#if i.kind === 'permission'}<HandIcon class="size-3.5 shrink-0 text-permission" />
					{:else if i.kind === 'task' && i.status !== 'completed'}<SquareIcon
							class="size-3.5 shrink-0"
						/>
					{:else if i.kind === 'task'}<SquareCheckIcon class="size-3.5 shrink-0" />
					{:else}<CheckIcon class="size-3.5 shrink-0" />{/if}
					<span class="min-w-0 truncate">
						{#if i.kind === 'permission'}Asked permission: {toolName(i.tool)}
							<span class="font-mono text-xs">{i.summary}</span>
						{:else if i.kind === 'task'}{i.subject}{:else}You answered{/if}
					</span>
					<time class="ml-auto shrink-0 text-xs tabular-nums">{fmtTime(i.at)}</time>
				</div>
			{:else if row.kind === 'fold'}
				<details open={row.items.some((t) => t.id === find.item)}>
					<summary
						class="flex cursor-pointer items-center gap-2 rounded-md px-2 py-1 text-[0.8125rem] select-none hover:bg-foreground/[0.05] [&::-webkit-details-marker]:hidden"
					>
						<ChevronRightIcon class="size-3.5 shrink-0 text-muted-foreground" />
						<span class="shrink-0">{row.told.text}</span>
						<span class="min-w-0 truncate font-mono text-[0.75rem] text-muted-foreground/70"
							>{row.told.detail}</span
						>
					</summary>
					{#each row.items as t (t.id)}{@render step(t, true)}{/each}
				</details>
			{:else}
				{@render step(row.item)}
			{/if}
		{/each}
	{/if}
</section>
