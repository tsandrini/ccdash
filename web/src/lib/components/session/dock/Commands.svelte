<script lang="ts">
	// The commands Claude left for you, above the shell they go to. One is
	// put at the prompt at a time, unsent, and only when the shell is at its
	// prompt; what the shell says of it is told here. When one went well the
	// next is put there by itself (if you like that); when one failed the
	// rest waits, and what it printed can go to Claude.
	import { onDestroy, untrack } from 'svelte';
	import ArrowDownToLineIcon from '@lucide/svelte/icons/arrow-down-to-line';
	import CheckIcon from '@lucide/svelte/icons/check';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import FolderIcon from '@lucide/svelte/icons/folder';
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square-reply';
	import MinusIcon from '@lucide/svelte/icons/minus';
	import XIcon from '@lucide/svelte/icons/x';
	import type TerminalView from '#lib/components/terminal/TerminalView.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { whatRan } from '#lib/commands.js';
	import { compose } from '#lib/find.svelte.js';
	import { fmtDuration } from '#lib/format.js';
	import type { Handed, Step } from '#lib/handed.svelte.js';
	import { layout } from '#lib/layout.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { blankIn, inBash, needsBash } from '#lib/shell-fit.js';
	import CopyButton from '#lib/components/app/CopyButton.svelte';
	import { copyAndSay } from '#lib/copied.js';
	import { cn } from '#lib/utils.js';
	import Command from './Command.svelte';

	let {
		list,
		able,
		view = undefined,
		ready = false,
		program = null,
		cwd = null,
		places = [],
		onopen
	}: {
		list: Handed;
		/** The machine keeps shells; without them the list is there to copy from. */
		able: boolean;
		/** The terminal in view; none while there is no shell. */
		view?: TerminalView | undefined;
		ready?: boolean;
		/** What is in front in its shell, as the machine last said. */
		program?: string | null;
		cwd?: string | null;
		/** Where else the session works. */
		places?: { name: string; path: string }[];
		/** Starts a shell. */
		onopen?: () => void;
	} = $props();

	/** A shell that says nothing of its prompt is given this long to have one. */
	const MUTE_MS = 2500;
	const SHELLS = ['sh', 'dash', 'ash', 'ksh', 'bash', 'zsh', 'fish', 'nu'];

	const track = $derived(view?.track);
	let mute = $state(false);
	let byItself = false;
	/** A bash was put at the prompt first, for this step. */
	let first = $state<string | null>(null);
	let folded = $state<boolean | null>(null);
	let looked = $state<Record<string, boolean>>({});

	$effect(() => {
		mute = false;
		if (!ready || track?.at !== 'unknown') return;
		const timer = setTimeout(() => (mute = true), MUTE_MS);
		return () => clearTimeout(timer);
	});
	const atPrompt = $derived(
		ready &&
			((track?.at === 'prompt' && track.calm) || (mute && (!program || SHELLS.includes(program))))
	);
	const fish = $derived(Boolean(track?.tells || program === 'fish') && !track?.inside);
	const left = $derived(list.left);
	const over = $derived(list.steps.length > 0 && !left.length);
	const closed = $derived(folded ?? over);
	const ran = $derived(list.steps.filter((s) => s.state === 'done').length);
	const owed = $derived(list.steps.find((s) => s.key === list.owed));
	const idle = $derived(!list.current && !owed && !list.failed);

	/** What goes to the prompt for a step, in the shell that is there. */
	const fitted = (s: Step) =>
		fish && !list.together(s.block) && needsBash(s.text) ? inBash(s.text) : s.text;

	function ask(s: Step) {
		byItself = false;
		first = null;
		list.owed = s.key;
		if (!view) onopen?.();
	}

	// Put there once the shell is at its prompt, never into what runs.
	$effect(() => {
		if (!owed || !view || !atPrompt) return;
		const [step, inside] = [owed, track?.inside];
		untrack(() => {
			// NOTE: you began to type: yours goes first
			if (byItself && track?.touched) return (list.owed = null);
			if (fish && !inside && list.together(step.block)) {
				if (first !== step.key && view.place('bash')) first = step.key;
				return;
			}
			const text = fitted(step);
			if (view.place(text)) {
				first = null;
				list.placed(step, text);
				check(step.key, text);
			}
		});
	});

	$effect(() => {
		const t = track;
		if (!t) return;
		/** The bash that was to come first did not. */
		const without = () => {
			if (first) first = list.owed = null;
		};
		t.onstart = (command) => {
			if (command !== 'bash') without();
			list.began(command);
		};
		t.ondrop = () => {
			without();
			list.dropped();
		};
		t.onend = (what) => {
			const step = list.ended(what);
			if (step?.state !== 'done' || step.code !== 0 || layout.now.carry !== 'itself') return;
			// NOTE: several browsers may hear of it: the one it is used from goes on
			if (!view?.seat.yours) return;
			const next = list.next;
			// NOTE: one you asked for meanwhile goes first
			if (!next || list.owed) return;
			byItself = true;
			list.owed = next.key;
		};
		return () => {
			t.onstart = () => {};
			t.onend = () => {};
			t.ondrop = () => {};
		};
	});

	// One that ran while nothing listened has ended: what came of it nobody knows.
	$effect(() => {
		if (track?.at !== 'prompt') return;
		untrack(() => {
			const lost = list.steps.find((s) => s.state === 'running');
			if (lost) list.set(lost, { state: 'done', code: null });
		});
	});

	/** Looks whether it is really there; a shell that drew its prompt anew may have lost it. */
	let looks: ReturnType<typeof setTimeout> | undefined;
	function check(key: string, text: string, tries = 2) {
		clearTimeout(looks);
		looks = setTimeout(() => {
			if (list.current?.key !== key || list.current.state !== 'placed') return;
			if (!view || track?.at !== 'prompt' || track.touched || view.holds(text) || !tries) return;
			view.place(text);
			check(key, text, tries - 1);
		}, 450);
	}
	onDestroy(() => clearTimeout(looks));

	const fence = (text: string, lang = '') => `\`\`\`${lang}\n${text}\n\`\`\``;
	function tell(s: Step) {
		const output = s.output ? `\n\nIt printed:\n\n${fence(s.output)}` : ' It printed nothing.';
		compose.add(
			`This failed with exit code ${s.code}:\n\n${fence(s.ran ?? s.text, 'sh')}${output}`
		);
	}
	function tellAll() {
		compose.add(whatRan(list.steps));
	}
	/** Copied where there is no shell here: it runs elsewhere. */
	const taken = (s: Step) => !able && list.set(s, { state: 'done', code: null });
	const rest = () => left.map((s) => s.text).join('\n');
	const short = (path: string) => path.replace(/^\/(?:home|Users)\/[^/]+/, '~');
	const quoted = (path: string) => (/^[\w./~-]+$/.test(path) ? path : `'${path}'`);
</script>

{#snippet mark(s: Step, n: number)}
	{@const next = idle && list.next?.key === s.key}
	<button
		type="button"
		class={cn(
			'mt-px flex size-5 shrink-0 items-center justify-center rounded-full border text-[0.65rem] font-medium tabular-nums',
			s.state === 'waiting' && (next ? 'border-foreground' : 'text-muted-foreground'),
			s.state === 'placed' && 'border-primary bg-primary text-primary-foreground',
			s.state === 'running' && 'border-transparent text-working',
			s.state === 'done' && 'border-transparent bg-your-turn/15 text-your-turn',
			s.state === 'done' && s.code !== 0 && 'bg-foreground/10 text-muted-foreground',
			s.state === 'failed' && 'border-transparent bg-critical/15 text-critical',
			s.state === 'skipped' && 'border-dashed text-muted-foreground'
		)}
		title={s.state === 'waiting' || s.state === 'placed'
			? 'Mark it as done: you ran it elsewhere'
			: 'Put it back on the list'}
		aria-label="{s.state}: {s.text}"
		onclick={() =>
			list.set(
				s,
				s.state === 'waiting' || s.state === 'placed'
					? { state: 'done', code: null }
					: { state: 'waiting', code: null, ms: null, output: '', ran: null }
			)}
	>
		{#if s.state === 'running'}<LoaderCircleIcon class="size-4 animate-spin" />
		{:else if s.state === 'done'}<CheckIcon class="size-3.5" />
		{:else if s.state === 'failed'}<XIcon class="size-3.5" />
		{:else if s.state === 'skipped'}<MinusIcon class="size-3" />
		{:else}{n}{/if}
	</button>
{/snippet}

<section class="@container flex min-h-0 flex-col text-sm" data-testid="commands">
	<header class="flex min-w-0 items-center gap-1.5">
		<button
			type="button"
			class="flex min-w-0 items-center gap-1.5 rounded-md px-1 py-1 hover:bg-foreground/[0.05]"
			aria-expanded={!closed}
			onclick={() => (folded = !closed)}
		>
			{#if closed}<ChevronRightIcon class="size-3.5 shrink-0 text-muted-foreground" />
			{:else}<ChevronDownIcon class="size-3.5 shrink-0 text-muted-foreground" />{/if}
			<span class="truncate font-medium" data-testid="commands-count"
				>{over ? 'All done' : `${ran} of ${list.steps.length} ran`}</span
			>
		</button>
		<span class="hidden h-1.5 min-w-10 flex-1 gap-0.5 @sm:flex" aria-hidden="true">
			{#each list.steps as s (s.key)}<i
					class={cn(
						'h-full max-w-10 flex-1 rounded-full bg-foreground/12',
						s.state === 'done' && 'bg-your-turn',
						s.state === 'failed' && 'bg-critical',
						s.state === 'running' && 'animate-pulse bg-working',
						s.state === 'placed' && 'bg-primary'
					)}
				></i>{/each}
		</span>
		<span class="ml-auto flex shrink-0 items-center gap-1">
			{#if over}
				<Button
					variant="outline"
					size="xs"
					disabled={Boolean(compose.why)}
					title={compose.why ?? 'Puts it into your message; you send it'}
					onclick={tellAll}><MessageSquareIcon /> Tell Claude</Button
				>
			{:else if !able}
				<CopyButton
					text={() => list.next?.text ?? ''}
					label="Copy the next"
					variant="default"
					class="data-[copied=done]:text-primary-foreground"
					disabled={!list.next}
					oncopied={() => list.next && taken(list.next)}
				/>
			{:else if idle && list.next}
				<Button
					size="xs"
					needs="shells:use"
					title="Puts it at the prompt, unsent: change it or press Enter"
					data-testid="commands-place"
					onclick={() => ask(list.next!)}
					><ArrowDownToLineIcon /> {ran ? 'Place the next' : 'Place the first'}</Button
				>
			{/if}
			<DropdownMenu.Root>
				<DropdownMenu.Trigger>
					{#snippet child({ props })}
						<Button {...props} variant="ghost" size="icon-xs" aria-label="More with these commands"
							><EllipsisIcon /></Button
						>
					{/snippet}
				</DropdownMenu.Trigger>
				<DropdownMenu.Content align="end" class="w-64">
					{#if able}
						<DropdownMenu.CheckboxItem
							checked={layout.now.carry === 'itself'}
							closeOnSelect={false}
							onCheckedChange={(on) => layout.set({ carry: on ? 'itself' : 'hand' })}
							>Place the next when one went well</DropdownMenu.CheckboxItem
						>
						<DropdownMenu.Separator />
					{/if}
					<DropdownMenu.Item
						disabled={!left.length}
						onSelect={() => void copyAndSay(rest(), 'Commands')}
						>Copy what is left</DropdownMenu.Item
					>
					<DropdownMenu.Item
						disabled={!left.length}
						onSelect={() => left.forEach((s) => list.set(s, { state: 'done', code: null }))}
						>I ran them elsewhere</DropdownMenu.Item
					>
					<DropdownMenu.Item
						onSelect={() =>
							list.steps.forEach((s) =>
								list.set(s, { state: 'waiting', code: null, ms: null, output: '', ran: null })
							)}>Start over</DropdownMenu.Item
					>
					{#if places.length && view}
						<DropdownMenu.Separator />
						<DropdownMenu.Label class="text-xs text-muted-foreground"
							>Take the shell to</DropdownMenu.Label
						>
						{#each places as p (p.path)}
							<DropdownMenu.Item
								disabled={!atPrompt || cwd === p.path}
								onSelect={() => view.place(`cd ${quoted(p.path)}`)}
							>
								<FolderIcon /><span class="min-w-0 truncate">{p.name}</span>
							</DropdownMenu.Item>
						{/each}
					{/if}
				</DropdownMenu.Content>
			</DropdownMenu.Root>
		</span>
	</header>

	{#if !closed}
		<ol class="mt-1 flex min-h-0 flex-col overflow-y-auto">
			{#each list.steps as s, i (s.key)}
				{@const blank = blankIn(s.text)}
				{#if s.about && s.about !== list.steps[i - 1]?.about}
					<li class="px-1 pt-2 pb-0.5 text-xs text-muted-foreground {i ? '' : 'pt-0.5'}">
						{s.about}
					</li>
				{/if}
				<li
					class={cn(
						'group/row rounded-md px-1.5 py-1',
						s.state === 'placed' && 'bg-primary/[0.07]',
						s.state === 'failed' && 'bg-critical/[0.06]'
					)}
					data-state={s.state}
				>
					<div class="flex items-start gap-2">
						{@render mark(s, i + 1)}
						<div
							class={cn(
								'min-w-0 flex-1',
								s.state === 'skipped' && 'line-through opacity-50',
								s.state === 'done' && 'opacity-60'
							)}
						>
							<Command code={s.ran ?? s.text} lines={3} buttons={false} />
						</div>
						<span class="flex shrink-0 items-center gap-0.5 text-xs text-muted-foreground">
							{#if s.state === 'running'}
								<span class="tabular-nums"
									>{fmtDuration(Math.max(0, live.now - (track?.since || live.now)))}</span
								>
							{:else if s.state === 'failed'}
								<span class="text-critical tabular-nums">exit {s.code}</span>
							{:else if s.ms !== null && s.ms >= 1000}
								<span class="tabular-nums">{fmtDuration(s.ms)}</span>
							{/if}
							{#if s.ran}<span title="You changed it. Claude wrote: {s.text}">changed</span>{/if}
							<span
								class="flex opacity-0 group-focus-within/row:opacity-100 group-hover/row:opacity-100 max-sm:opacity-100"
							>
								{#if able && s.state !== 'running' && s.state !== 'placed'}
									<Button
										variant="ghost"
										size="icon-xs"
										aria-label="Place this one at the prompt"
										title="Place this one at the prompt"
										needs="shells:use"
										onclick={() => ask(s)}><ArrowDownToLineIcon /></Button
									>
								{/if}
								<CopyButton text={s.text} oncopied={() => taken(s)} />
								{#if s.state === 'waiting' || s.state === 'placed'}
									<Button
										variant="ghost"
										size="icon-xs"
										aria-label="Skip"
										title="Skip"
										onclick={() => list.set(s, { state: 'skipped' })}><MinusIcon /></Button
									>
								{/if}
							</span>
						</span>
					</div>
					{#if s.state !== 'done' && s.state !== 'skipped'}
						<div class="flex flex-col gap-1.5 pl-7 text-xs empty:hidden">
							{#if blank && s.state !== 'failed'}
								<p class="text-warning">
									Fill in <code class="font-mono">{blank}</code> before you run it.
								</p>
							{/if}
							{#if s.state === 'failed'}
								{#if s.output}
									<pre
										class="overflow-auto rounded bg-background/70 px-2 py-1.5 font-mono text-[0.72rem] leading-[1.45] break-words whitespace-pre-wrap {looked[
											s.key
										]
											? 'max-h-80'
											: 'max-h-24'}">{looked[s.key]
											? s.output
											: s.output.split('\n').slice(-6).join('\n')}</pre>
								{/if}
								<div class="flex flex-wrap items-center gap-1 pb-0.5">
									<Button
										size="xs"
										disabled={Boolean(compose.why)}
										title={compose.why ??
											'Puts the command and what it printed into your message; you send it'}
										data-testid="commands-tell"
										onclick={() => tell(s)}><MessageSquareIcon /> Tell Claude</Button
									>
									{#if able}<Button variant="outline" size="xs" onclick={() => ask(s)}
											>Place it again</Button
										>{/if}
									<Button
										variant="ghost"
										size="xs"
										onclick={() => {
											list.set(s, { state: 'done' });
											if (able && list.next) ask(list.next);
										}}>Go on anyway</Button
									>
									{#if s.output.split('\n').length > 6}<Button
											variant="ghost"
											size="xs"
											class="ml-auto"
											onclick={() => (looked[s.key] = !looked[s.key])}
											>{looked[s.key] ? 'Less' : 'All of it'}</Button
										>{/if}
								</div>
							{/if}
						</div>
					{/if}
				</li>
			{/each}
		</ol>
		{#if able}
			{@const now = list.current}
			<!-- NOTE: always there and one line high: the terminal below must not change its size -->
			<p
				class="mt-1 flex h-6 min-w-0 shrink-0 items-center gap-1.5 border-t px-1.5 pt-1 text-xs text-muted-foreground"
				role="status"
				data-testid="commands-says"
			>
				{#if owed}
					<LoaderCircleIcon class="size-3 shrink-0 animate-spin" />
					<span class="min-w-0 truncate"
						>{#if first === owed.key}Press Enter for a bash first: this block sets things its next
							commands use{:else if track?.at === 'running'}Goes there when
							<code class="font-mono">{track.command ?? 'what runs'}</code> is done{:else if program && program !== 'tmux' && !SHELLS.includes(program) && track?.at !== 'prompt'}Waits:
							{program} has this shell{:else}Waits for the prompt…{/if}</span
					>
					<button type="button" class="shrink-0 underline" onclick={() => (list.owed = null)}
						>Don't</button
					>
				{:else if now?.state === 'placed'}
					<span
						class="min-w-0 truncate font-medium text-foreground"
						title={fitted(now) === now.text ? '' : 'It is written for bash, and your shell is fish'}
						>At the prompt: change it, or press Enter{fitted(now) === now.text
							? ''
							: ' (through bash -c)'}</span
					>
				{:else if now}
					<span class="min-w-0 truncate"
						>Runs for {fmtDuration(Math.max(0, live.now - (track?.since || live.now)))}</span
					>
				{:else if list.failed}
					<span class="min-w-0 truncate">The rest waits for you</span>
				{/if}
				{#if cwd}<span
						class="ml-auto flex min-w-0 shrink items-center gap-1"
						title="Where the shell below is now: {cwd}"
						><FolderIcon class="size-3 shrink-0" /><span class="truncate">{short(cwd)}</span></span
					>{/if}
			</p>
		{/if}
	{/if}
</section>
