<script lang="ts">
	// The Terminals area: every shell the machines keep, and one of them
	// open below. A shell is a real one on its machine (tmux keeps it): it
	// runs on when this page, or the browser, is closed, and is here again
	// from any device. Open takes it over from wherever else it is open.
	// Commands another page sends along (a worktree's Land) get a shell of
	// their own here and wait above it, to be placed one at a time.
	import { untrack } from 'svelte';
	import type { ColumnDef } from '@tanstack/table-core';
	import { page } from '$app/state';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { Unauthorized } from '#lib/api/client.js';
	import { killTerminal } from '#lib/api/index.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import DataTable from '#lib/components/data-table/DataTable.svelte';
	import RunStrip from '#lib/components/terminal/RunStrip.svelte';
	import TerminalView, { type TerminalState } from '#lib/components/terminal/TerminalView.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { renderSnippet } from '#lib/components/ui/data-table/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { fmtDuration } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { searchWords } from '#lib/match.js';
	import { handoffs, Queue } from '#lib/run.svelte.js';
	import { needs } from '#lib/access.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { label } from '#lib/session.js';
	import { shellName, useTerminals, type HostShell } from '#lib/terminals.svelte.js';
	import { ViewState } from '#lib/view.svelte.js';

	const store = useTerminals();
	const view = new ViewState('terminals', {
		q: '',
		sort: '-started',
		page: 1,
		size: 25,
		cols: [] as string[],
		// the shell open below, as `<host>/<id>`
		open: ''
	});

	/** Shells started here, from before the machines list them. */
	let fresh = $state<
		{ key: string; host: string; cwd: string; id: string | null; title?: string }[]
	>([]);
	let counter = 0;
	/** The commands a worktree's Land (or another page) sent along, for the shell opened for them. */
	const queue = new Queue();
	let terminal = $state<TerminalView>();
	let phase = $state<TerminalState>('connecting');
	let newHost = $state('');
	let newCwd = $state('');
	let ending = $state<HostShell | null>(null);
	let error = $state('');

	const able = $derived(live.hosts.filter((h) => h.connected && h.features.terminal));
	const rows = $derived(
		store.shells.filter((s) => !scope.current.host || s.host === scope.current.host)
	);
	const words = $derived(searchWords(view.value.q));
	const opened = $derived.by(() => {
		const [host, id] = view.value.open.split('/');
		if (!host || !id) return null;
		const started = fresh.find((f) => f.key === id || f.id === id);
		return {
			host,
			id: started ? started.id : id,
			key: started?.key ?? id,
			cwd: started?.cwd ?? '',
			title: started?.title,
			fresh: Boolean(started)
		};
	});
	const openedShell = $derived(
		opened ? (store.shells.find((s) => s.host === opened.host && s.id === opened.id) ?? null) : null
	);

	// NOTE: a link from elsewhere (`?host=…`) preselects the machine for a new shell
	$effect(() => {
		const asked = page.url.searchParams.get('host') ?? scope.current.host;
		if (!newHost)
			newHost = asked && able.some((h) => h.name === asked) ? asked : (able[0]?.name ?? '');
	});

	/** Starts a shell on `host` in `cwd` and opens it below. */
	function startOn(host: string, cwd: string, title?: string) {
		const key = `new-${++counter}`;
		fresh = [...fresh, { key, host, cwd, id: null, title }];
		view.value.open = `${host}/${key}`;
	}

	function start() {
		if (newHost) startOn(newHost, newCwd.trim());
	}

	// Commands sent along from another page: a shell of their own, and the
	// strip puts the first at its prompt once it is ready.
	$effect(() => {
		if (!handoffs.waiting || !live.ready) return;
		untrack(() => {
			const handoff = handoffs.take();
			if (!handoff) return;
			if (!able.some((h) => h.name === handoff.host)) {
				error = `${handoff.host} is offline or keeps no shells: the commands were not placed.`;
				return;
			}
			// NOTE: none from the New menu: a shell alone
			if (handoff.commands.length) queue.load(handoff.commands);
			queue.pressed = false;
			startOn(handoff.host, handoff.cwd, handoff.title);
		});
	});

	async function end(shell: HostShell) {
		ending = null;
		try {
			await killTerminal(shell.id, shell.host);
			if (view.value.open === `${shell.host}/${shell.id}`) view.value.open = '';
			error = '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			error = e instanceof Error ? e.message : String(e);
		}
	}

	const textOf = (s: HostShell) => [shellName(s), s.host, s.cwd, s.command].join(' ');
	const columns: ColumnDef<HostShell>[] = [
		{
			id: 'name',
			accessorFn: (s) => shellName(s),
			header: 'Shell',
			cell: ({ row }) => renderSnippet(nameCell, row.original),
			enableHiding: false,
			meta: { label: 'Shell' }
		},
		{
			id: 'host',
			accessorFn: (s) => s.host,
			header: 'Machine',
			cell: ({ row }) => renderSnippet(machineCell, row.original),
			meta: { label: 'Machine' }
		},
		{
			id: 'cwd',
			accessorFn: (s) => s.cwd,
			header: 'Directory',
			cell: ({ row }) => renderSnippet(text, { text: row.original.cwd, mono: true }),
			meta: { label: 'Directory', cellClass: 'max-w-96' }
		},
		{
			id: 'command',
			accessorFn: (s) => s.command,
			header: 'Running',
			cell: ({ row }) => renderSnippet(text, { text: row.original.command, mono: true }),
			meta: { label: 'Running', title: 'The program in its foreground' }
		},
		{
			id: 'session',
			header: 'Session',
			cell: ({ row }) => renderSnippet(sessionCell, row.original),
			enableSorting: false,
			meta: { label: 'Session', title: 'The Claude Code session it was opened for' }
		},
		{
			id: 'started',
			accessorFn: (s) => s.created_at,
			header: 'Started',
			cell: ({ row }) => renderSnippet(startedCell, row.original),
			sortDescFirst: true,
			meta: { label: 'Started', headClass: 'text-right', cellClass: 'text-right' }
		},
		{
			id: '_actions',
			header: () => renderSnippet(noHeader),
			cell: ({ row }) => renderSnippet(actionsCell, row.original),
			enableSorting: false,
			enableHiding: false,
			meta: { headClass: 'w-32', cellClass: 'w-32 text-right' }
		}
	];
</script>

<svelte:head>
	<title>Terminals · ccdash</title>
</svelte:head>

{#snippet noHeader()}<span class="sr-only">Actions</span>{/snippet}

{#snippet nameCell(s: HostShell)}
	<button
		type="button"
		class="flex min-w-0 items-center gap-1.5 text-left font-medium hover:underline"
		onclick={() => (view.value.open = `${s.host}/${s.id}`)}
		{...needs('shells:use')}
	>
		<i
			class="inline-block size-1.5 shrink-0 rounded-full {s.attached ? 'bg-your-turn' : 'bg-idle'}"
			title={s.attached ? 'A browser is on it' : 'Nobody is on it; it runs on'}
			aria-hidden="true"
		></i>
		<span class="truncate"><Highlight text={shellName(s)} {words} /></span>
	</button>
{/snippet}

{#snippet text({ text, mono = false }: { text: string; mono?: boolean })}
	<span class="block truncate text-xs text-muted-foreground {mono ? 'font-mono' : ''}" title={text}
		><Highlight {text} {words} /></span
	>
{/snippet}

{#snippet machineCell(s: HostShell)}
	<span class="text-xs whitespace-nowrap text-muted-foreground">
		<Highlight text={s.host} {words} />{#if !live.connected(s.host)}
			<span title="Its shells run on; they are here again when it is back">· offline</span>{/if}
	</span>
{/snippet}

{#snippet sessionCell(s: HostShell)}
	{@const session = s.session ? live.sessions.get(s.session) : undefined}
	{#if s.session}
		<a class="block max-w-56 truncate text-xs hover:underline" href="/sessions/{s.session}"
			>{session ? label(session) : s.session.slice(0, 8)}</a
		>
	{:else}
		<span class="text-xs text-muted-foreground">—</span>
	{/if}
{/snippet}

{#snippet startedCell(s: HostShell)}
	<span class="text-xs whitespace-nowrap text-muted-foreground tabular-nums"
		>{fmtDuration(Math.max(0, live.now - s.created_at))} ago</span
	>
{/snippet}

{#snippet actionsCell(s: HostShell)}
	<span class="flex justify-end gap-1">
		<Button
			variant="outline"
			size="xs"
			disabled={!live.connected(s.host)}
			needs="shells:use"
			onclick={() => (view.value.open = `${s.host}/${s.id}`)}>Open</Button
		>
		<Button
			variant="ghost"
			size="xs"
			disabled={!live.connected(s.host)}
			needs="shells:use"
			onclick={() => (ending = s)}>End…</Button
		>
	</span>
{/snippet}

{#snippet card(s: HostShell)}
	<div class="flex min-w-0 flex-col gap-1.5" data-testid="shell-card">
		<span class="flex min-w-0 items-center gap-2">
			<span class="min-w-0 flex-1">{@render nameCell(s)}</span>
			{@render actionsCell(s)}
		</span>
		<span class="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
			{@render machineCell(s)}
			<span class="min-w-0 truncate font-mono" title={s.cwd}
				><Highlight text={s.cwd} {words} /></span
			>
			{@render startedCell(s)}
		</span>
		{#if s.session}{@render sessionCell(s)}{/if}
	</div>
{/snippet}

{#snippet actions()}
	{#if able.length}
		<form
			class="flex flex-wrap items-center gap-2"
			onsubmit={(e) => {
				e.preventDefault();
				start();
			}}
		>
			{#if able.length > 1}
				<SmartSelect
					bind:value={newHost}
					options={able.map((h) => ({ value: h.name, label: h.name }))}
					label="Machine"
					class="h-8 w-36 text-sm"
				/>
			{/if}
			<Input
				bind:value={newCwd}
				class="h-8 w-64 text-sm"
				placeholder="Directory (home when empty)"
				aria-label="Directory of the new shell"
			/>
			<Button type="submit" size="sm" class="h-8" needs="shells:use" data-testid="terminal-start">
				<PlusIcon /> New shell
			</Button>
		</form>
	{/if}
{/snippet}

<div class="mx-auto flex h-full w-full max-w-7xl flex-col gap-4 p-4">
	<header class="flex flex-col">
		<h1 class="text-lg font-semibold">Terminals</h1>
		<p class="text-sm text-muted-foreground">
			Shells on your machines, kept there: they run on when this page is closed.
		</p>
	</header>
	{#if live.ready && !live.anyHost('terminal')}
		<p class="text-sm text-muted-foreground">
			No machine keeps shells. Turn them on in a collector (<code class="font-mono"
				>services.ccdash.shells.enable</code
			>, or
			<code class="font-mono">[shells] enable = true</code>); it needs tmux.
		</p>
	{:else}
		{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
		<DataTable
			name="terminals"
			{columns}
			{rows}
			rowId={(s) => `${s.host}/${s.id}`}
			text={textOf}
			bind:search={view.value.q}
			bind:sort={view.value.sort}
			bind:page={view.value.page}
			bind:size={view.value.size}
			bind:hidden={view.value.cols}
			loading={store.hosts === null && !store.failed}
			label="Shells"
			noun="shell"
			searchHint="Search names, machines, directories"
			emptyText="No shell is running. Start one here, or from a session's side pane."
			rowClass={(s) => (view.value.open === `${s.host}/${s.id}` ? 'bg-muted/50' : '')}
			{card}
			cardBelow={900}
			{actions}
		/>
		{#if opened}
			{#key opened.key}
				<section class="flex min-h-96 flex-1 flex-col gap-1" data-testid="terminal-open">
					<span class="flex items-center gap-2 text-sm">
						<span class="font-medium"
							>{openedShell ? shellName(openedShell) : opened.fresh ? 'new shell' : 'shell'}</span
						>
						<span class="text-muted-foreground">on {opened.host}</span>
						<Button variant="ghost" size="xs" class="ml-auto" onclick={() => (view.value.open = '')}
							>Close (it runs on)</Button
						>
					</span>
					<RunStrip {queue} view={terminal} ready={phase === 'ready'} fresh={opened.fresh} />
					<TerminalView
						bind:this={terminal}
						host={opened.host}
						id={opened.id}
						cwd={opened.cwd}
						title={opened.title}
						class="min-h-0 flex-1"
						onstate={(state) => (phase = state)}
						onid={(id) => {
							fresh = fresh.map((f) => (f.key === opened.key ? { ...f, id } : f));
							// NOTE: the link names the shell from here on, so it opens again after a reload
							view.value.open = `${opened.host}/${id}`;
						}}
					/>
				</section>
			{/key}
		{/if}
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
			{@const shell = ending}
			<Dialog.Header>
				<Dialog.Title>End “{shellName(shell)}” on {shell.host}?</Dialog.Title>
				<Dialog.Description>
					The shell ends with everything running in it ({shell.command || 'a shell'} in
					{shell.cwd}).
				</Dialog.Description>
			</Dialog.Header>
			<Dialog.Footer>
				<Button variant="outline" onclick={() => (ending = null)}>Cancel</Button>
				<Button variant="destructive" needs="shells:use" onclick={() => end(shell)}>End it</Button>
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
