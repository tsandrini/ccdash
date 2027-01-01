<script lang="ts">
	// The pane's Terminal tab: the shells opened for this session on its
	// machine, one tab each, and a new one in the session's directory or in
	// a worktree it works in. They are real shells kept on the machine:
	// closing the pane, or the browser, leaves them running.
	// Above the terminal wait the commands of a code block whose Run was
	// pressed: each is placed at the prompt unsent, to be read, changed
	// and sent with Enter, or skipped.
	import { untrack } from 'svelte';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import Commands from '../dock/Commands.svelte';
	import RunStrip from '#lib/components/terminal/RunStrip.svelte';
	import TerminalView, { type TerminalState } from '#lib/components/terminal/TerminalView.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { Handed } from '#lib/handed.svelte.js';
	import type { PaneProps } from '#lib/pane.svelte.js';
	import { useRunner } from '#lib/run.svelte.js';
	import { ender, renameShell, shellMenu, type ShellRef } from '#lib/shell-menu.svelte.js';
	import { shellName, useTerminals } from '#lib/terminals.svelte.js';
	import { cn } from '#lib/utils.js';
	import { sessionWorktrees } from '#lib/worktrees.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';

	let {
		session: s,
		target,
		ontarget,
		list = undefined,
		active = true
	}: PaneProps & {
		/** The commands Claude left, gone through above the shell. */
		list?: Handed;
		/** It is in view: hidden it stays connected. */
		active?: boolean;
	} = $props();

	const store = useTerminals();
	const runner = useRunner();
	const worktrees = useWorktrees();

	/** `cwd` is where one from here was started, `at` where the shell is now. */
	type Tab = { key: string; id: string | null; name: string; cwd?: string; at?: string };

	/** Shells started from this tab, from before they have an id. */
	let started = $state<{ key: string; id: string | null; cwd: string }[]>([]);
	let counter = 0;
	/** The tabs whose terminal was shown at least once, and so is mounted. */
	let shown = $state<Record<string, true>>({});
	let views = $state<Record<string, TerminalView | undefined>>({});
	let states = $state<Record<string, TerminalState>>({});

	const able = $derived(live.connected(s.host) && live.features(s.host).terminal);
	const kept = $derived(store.shells.filter((sh) => sh.host === s.host && sh.session === s.id));
	const tabs = $derived.by((): Tab[] => {
		const mine = started.map((t): Tab => {
			const shell = kept.find((sh) => sh.id === t.id);
			return { ...t, name: shell ? shellName(shell) : 'new shell', at: shell?.cwd };
		});
		const others = kept
			.filter((sh) => !started.some((t) => t.id === sh.id))
			.map((sh): Tab => ({ key: sh.id, id: sh.id, name: shellName(sh), at: sh.cwd }));
		return [...others, ...mine];
	});
	const current = $derived(
		tabs.find((t) => t.key === target || (t.id !== null && t.id === target)) ?? tabs.at(-1) ?? null
	);
	/** The worktrees the session works in: other places to start a shell. */
	const places = $derived(
		sessionWorktrees(s, worktrees.copies).filter((w) => w.path !== s.cwd.replace(/\/+$/, ''))
	);

	/** Starts a shell in `cwd`: the session's directory unless told. */
	function open(cwd: string = s.cwd) {
		const key = `new-${++counter}`;
		started = [...started, { key, id: null, cwd }];
		ontarget(key);
	}

	// The shown tab's terminal is mounted from then on.
	$effect(() => {
		if (current && !shown[current.key]) shown[current.key] = true;
	});

	// Run was pressed: a shell comes up when there is none; the strip puts
	// the first command at its prompt once it is ready.
	$effect(() => {
		if (!runner?.queue.pressed) return;
		// NOTE: not before the kept shells are known: one of them takes the commands
		if (store.hosts === null && !store.failed) return;
		untrack(() => {
			runner.queue.pressed = false;
			if (list) {
				list.run(runner.queue.left);
				runner.queue.clear();
			}
			if (able && !tabs.length) open();
		});
	});

	/** A tab's shell, for its menu and the questions it asks. */
	const shellOf = (tab: Tab): ShellRef => ({
		id: tab.id,
		host: s.host,
		name: tab.name,
		cwd: tab.at,
		kept: kept.find((sh) => sh.id === tab.id),
		ended: () => (started = started.filter((t) => t.key !== tab.key))
	});
</script>

<div class="flex h-full min-h-0 flex-col gap-2" data-testid="pane-terminal">
	{#if !able}
		<p class="text-sm text-muted-foreground" data-testid="terminal-unavailable">
			{#if !live.connected(s.host)}
				{s.host} is offline. Its shells run on and are here again when it is back.
			{:else}
				{s.host} keeps no shells. Turn them on in its collector (<code class="font-mono"
					>services.ccdash.shells.enable</code
				>, or
				<code class="font-mono">[shells] enable = true</code>); it needs tmux.
			{/if}
		</p>
	{:else}
		<div class="flex flex-wrap items-center gap-1" role="tablist" aria-label="Shells">
			{#each tabs as t (t.key)}
				<button
					type="button"
					role="tab"
					aria-selected={t.key === current?.key}
					class={cn(
						'inline-flex max-w-48 items-center gap-1.5 rounded-md border px-2 py-1 text-xs',
						t.key === current?.key
							? 'bg-sidebar-accent font-medium'
							: 'text-muted-foreground hover:bg-accent/40'
					)}
					title="{t.name}: double-click to name it"
					onclick={() => ontarget(t.id ?? t.key)}
					ondblclick={() => renameShell(shellOf(t))}
					{@attach contextMenu(() => shellMenu(shellOf(t)))}
				>
					<i
						class={cn(
							'inline-block size-1.5 shrink-0 rounded-full',
							states[t.key] === 'ready'
								? 'bg-your-turn'
								: states[t.key] === 'connecting' || states[t.key] === 'lost'
									? 'bg-working'
									: 'bg-idle'
						)}
						aria-hidden="true"
					></i>
					<span class="truncate">{t.name}</span>
				</button>
			{/each}
			{#if places.length}
				<DropdownMenu.Root>
					<DropdownMenu.Trigger>
						{#snippet child({ props })}
							<Button
								{...props}
								variant="ghost"
								size="xs"
								needs="shells:use"
								data-testid="terminal-new"
							>
								<PlusIcon /> New shell
							</Button>
						{/snippet}
					</DropdownMenu.Trigger>
					<DropdownMenu.Content align="start" class="max-w-80">
						<DropdownMenu.Item onSelect={() => open()}>
							<span class="min-w-0">
								<span class="block">In the session's directory</span>
								<span class="block truncate font-mono text-xs text-muted-foreground">{s.cwd}</span>
							</span>
						</DropdownMenu.Item>
						{#each places as w (w.path)}
							<DropdownMenu.Item onSelect={() => open(w.path)}>
								<span class="min-w-0">
									<span class="block">In the worktree {w.name}</span>
									<span class="block truncate font-mono text-xs text-muted-foreground"
										>{w.path}</span
									>
								</span>
							</DropdownMenu.Item>
						{/each}
					</DropdownMenu.Content>
				</DropdownMenu.Root>
			{:else}
				<Button
					variant="ghost"
					size="xs"
					title="A new shell in {s.cwd}"
					needs="shells:use"
					data-testid="terminal-new"
					onclick={() => open()}
				>
					<PlusIcon /> New shell
				</Button>
			{/if}
			{#if current}
				<span class="ml-auto flex items-center gap-1 text-muted-foreground">
					<Button
						variant="ghost"
						size="xs"
						disabled={!current.id}
						needs="shells:use"
						onclick={() => renameShell(shellOf(current))}>Rename…</Button
					>
					<Button
						variant="ghost"
						size="xs"
						data-testid="terminal-end"
						needs="shells:use"
						onclick={() => ender.ask(shellOf(current))}>End it…</Button
					>
				</span>
			{/if}
		</div>

		{#if list}
			{#if list.steps.length}
				{@const shell = kept.find((sh) => sh.id === current?.id)}
				<div
					class="flex max-h-[55%] shrink-0 flex-col overflow-hidden rounded-md border bg-card/50 p-1.5"
				>
					<Commands
						{list}
						{able}
						view={current ? views[current.key] : undefined}
						ready={Boolean(current && states[current.key] === 'ready')}
						program={shell?.command ?? null}
						cwd={(current && views[current.key]?.track.cwd) ?? shell?.cwd ?? current?.cwd ?? null}
						places={[{ name: "The session's directory", path: s.cwd }, ...places]}
						onopen={() => open()}
					/>
				</div>
			{/if}
		{:else if runner}
			<RunStrip
				queue={runner.queue}
				view={current ? views[current.key] : undefined}
				ready={Boolean(current && states[current.key] === 'ready')}
				fresh={Boolean(current && started.some((t) => t.key === current.key))}
			/>
		{/if}

		{#if !tabs.length}
			<p class="text-sm text-muted-foreground">
				No shell for this session yet. A new one starts in
				<code class="font-mono break-all">{s.cwd}</code> on {s.host}{places.length
					? ', or in a worktree the session works in,'
					: ''} and keeps running there when this pane, or the browser, is closed.
			</p>
		{/if}
		<div class="relative min-h-0 flex-1">
			{#each tabs.filter((t) => shown[t.key]) as t (t.key)}
				<TerminalView
					bind:this={views[t.key]}
					host={s.host}
					id={t.id}
					cwd={t.cwd ?? s.cwd}
					session={s.id}
					active={active && t.key === current?.key}
					class={cn('absolute inset-0', t.key !== current?.key && 'hidden')}
					onid={(id) => {
						started = started.map((x) => (x.key === t.key ? { ...x, id } : x));
					}}
					onstate={(state) => (states[t.key] = state)}
				/>
			{/each}
		</div>
	{/if}
</div>
