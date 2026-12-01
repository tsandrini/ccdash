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
	import { Unauthorized } from '#lib/api/client.js';
	import { killTerminal, renameTerminal } from '#lib/api/index.js';
	import TerminalView, { type TerminalState } from '#lib/components/terminal/TerminalView.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { PaneProps } from '#lib/pane.svelte.js';
	import { useRunner } from '#lib/run.svelte.js';
	import { shellName, useTerminals } from '#lib/terminals.svelte.js';
	import { cn } from '#lib/utils.js';
	import { sessionWorktrees } from '#lib/worktrees.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';

	let { session: s, target, ontarget }: PaneProps = $props();

	/** A shell that just started takes a moment to draw its prompt. */
	const PROMPT_MS = 500;

	const store = useTerminals();
	const runner = useRunner();
	const worktrees = useWorktrees();

	type Tab = { key: string; id: string | null; name: string; cwd?: string };

	/** Shells started from this tab, from before they have an id. */
	let started = $state<{ key: string; id: string | null; cwd: string }[]>([]);
	let counter = 0;
	/** The tabs whose terminal was shown at least once, and so is mounted. */
	let shown = $state<Record<string, true>>({});
	let views = $state<Record<string, TerminalView | undefined>>({});
	let states = $state<Record<string, TerminalState>>({});
	let renaming = $state<string | null>(null);
	let name = $state('');
	let ending = $state<Tab | null>(null);
	let error = $state('');
	/** A command waits for the shell to be ready, to be placed by itself. */
	let placeWhenReady = $state(false);
	/** A command was not placed: a program has the shell's whole screen. */
	let busy = $state(false);

	const able = $derived(live.connected(s.host) && live.features(s.host).terminal);
	const kept = $derived(store.shells.filter((sh) => sh.host === s.host && sh.session === s.id));
	const tabs = $derived.by((): Tab[] => {
		const mine = started.map((t): Tab => {
			const shell = kept.find((sh) => sh.id === t.id);
			return { ...t, name: shell ? shellName(shell) : 'new shell' };
		});
		const others = kept
			.filter((sh) => !started.some((t) => t.id === sh.id))
			.map((sh): Tab => ({ key: sh.id, id: sh.id, name: shellName(sh) }));
		return [...others, ...mine];
	});
	const current = $derived(
		tabs.find((t) => t.key === target || (t.id !== null && t.id === target)) ?? tabs.at(-1) ?? null
	);
	const waiting = $derived(runner?.queue.left ?? []);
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

	/** Places the next waiting command at the current shell's prompt. */
	function place() {
		const view = current && views[current.key];
		if (!view || !runner || states[current!.key] !== 'ready') return;
		const command = runner.queue.left[0];
		if (command === undefined) return;
		busy = !view.place(command);
		if (!busy) runner.queue.take();
	}

	// The shown tab's terminal is mounted from then on.
	$effect(() => {
		if (current && !shown[current.key]) shown[current.key] = true;
	});

	// Run was pressed: a shell comes up when there is none, and the first
	// command lands at its prompt once it is ready. Once per press.
	$effect(() => {
		if (!runner?.queue.pressed) return;
		// NOTE: not before the kept shells are known: one of them takes the commands
		if (store.hosts === null && !store.failed) return;
		untrack(() => {
			runner.queue.pressed = false;
			placeWhenReady = true;
			if (able && !tabs.length) open();
		});
	});
	$effect(() => {
		if (!placeWhenReady || !current || states[current.key] !== 'ready') return;
		placeWhenReady = false;
		const fresh = untrack(() => started.some((t) => t.key === current.key));
		setTimeout(place, fresh ? PROMPT_MS : 0);
	});

	const failed = (e: unknown) => {
		if (e instanceof Unauthorized) live.needToken = true;
		error = e instanceof Error ? e.message : String(e);
	};

	async function rename(tab: Tab) {
		renaming = null;
		if (!tab.id || !name.trim()) return;
		try {
			await renameTerminal(tab.id, s.host, name.trim());
			error = '';
		} catch (e) {
			failed(e);
		}
	}

	async function end(tab: Tab) {
		ending = null;
		try {
			if (tab.id) await killTerminal(tab.id, s.host);
			started = started.filter((t) => t.key !== tab.key);
			error = '';
		} catch (e) {
			failed(e);
		}
	}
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
				{#if renaming === t.key}
					<form
						class="flex items-center gap-1"
						onsubmit={(e) => {
							e.preventDefault();
							rename(t);
						}}
					>
						<Input bind:value={name} class="h-7 w-40 text-xs" maxlength={80} autofocus />
						<Button type="submit" size="xs">Name</Button>
					</form>
				{:else}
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
						ondblclick={() => {
							if (!t.id) return;
							name = t.name;
							renaming = t.key;
						}}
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
				{/if}
			{/each}
			{#if places.length}
				<DropdownMenu.Root>
					<DropdownMenu.Trigger>
						{#snippet child({ props })}
							<Button {...props} variant="ghost" size="xs" data-testid="terminal-new">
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
					data-testid="terminal-new"
					onclick={() => open()}
				>
					<PlusIcon /> New shell
				</Button>
			{/if}
			{#if current}
				<Button
					variant="ghost"
					size="xs"
					class="ml-auto text-muted-foreground"
					data-testid="terminal-end"
					onclick={() => (ending = current)}>End it…</Button
				>
			{/if}
		</div>
		{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}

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
					disabled={!current || states[current.key] !== 'ready'}
					title="Puts it at the prompt, unsent: change it or press Enter"
					data-testid="run-place"
					onclick={place}>Place at the prompt</Button
				>
				<Button variant="ghost" size="xs" onclick={() => runner?.queue.take()}>Skip</Button>
				<Button variant="ghost" size="xs" onclick={() => runner?.queue.clear()}>Clear</Button>
				{#if busy}
					<span class="basis-full text-muted-foreground" role="status" data-testid="run-busy">
						A program has this shell's screen. Leave it first, or start a new shell.
					</span>
				{/if}
			</div>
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
					active={t.key === current?.key}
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

<Dialog.Root
	open={ending !== null}
	onOpenChange={(open) => {
		if (!open) ending = null;
	}}
>
	<Dialog.Content>
		{#if ending}
			{@const tab = ending}
			<Dialog.Header>
				<Dialog.Title>End “{tab.name}”?</Dialog.Title>
				<Dialog.Description>
					The shell on {s.host} ends with everything running in it. Closing the pane instead leaves it
					running.
				</Dialog.Description>
			</Dialog.Header>
			<Dialog.Footer>
				<Button variant="outline" onclick={() => (ending = null)}>Cancel</Button>
				<Button variant="destructive" onclick={() => end(tab)}>End it</Button>
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
