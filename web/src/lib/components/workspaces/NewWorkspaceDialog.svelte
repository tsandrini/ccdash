<script lang="ts">
	// New workspace: a new directory, or one a machine has, and what every
	// machine does about it, checked while it is typed. The directory is
	// called as the workspace's identifier: of a new one the owner picks what
	// it lies in, an existing one gives the identifier. A directory another
	// machine has in the same place waits for the owner's word: it may be
	// anything.
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { Unauthorized } from '#lib/api/client.js';
	import { checkWorkspace, createWorkspace } from '#lib/api/index.js';
	import type { LookedAt, MadeWorkspace, WorkspaceCheck } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';
	import { projects } from '#lib/projects.svelte.js';
	import {
		besideOthers,
		directoryProblem,
		firstHost,
		identifierOf,
		identifierProblem,
		joinDir,
		lastOf,
		nameProblem,
		newRows,
		parentDir,
		rowsProblem,
		sentence,
		type Said
	} from '#lib/workspace-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';
	import DirectoryPicker from './DirectoryPicker.svelte';
	import NewWorkspaceMachines from './NewWorkspaceMachines.svelte';

	let { open = $bindable(false) }: { open?: boolean } = $props();

	const uid = $props.id();
	const CHECK_AFTER_MS = 250;

	let mode = $state<'new' | 'existing'>('new');
	/** The machine the directory is typed or looked for on. */
	let on = $state('');
	let name = $state('');
	/** Of a new directory; an existing one has its own name. */
	let identifier = $state('');
	/** What a new directory lies in, or the existing one. */
	let directory = $state('');
	/** The owner wrote it: it follows the others no more. */
	let named = $state(false);
	let identified = $state(false);
	let walked = $state(false);
	let choosing = $state(false);
	let seen = $state<LookedAt | null>(null);
	let picks = $state<string[]>([]);
	let unseen = $state('');
	let check = $state<WorkspaceCheck | null>(null);
	/** What `check` is of; another place is asked about anew. */
	let checked = $state('');
	let said = $state<Record<string, Said>>({});
	let busy = $state(false);
	let error = $state('');
	let done = $state<MadeWorkspace | null>(null);

	const hosts = $derived(
		live.hosts.filter((h) => h.connected).map((h) => ({ value: h.name, label: h.name }))
	);
	const id = $derived(
		mode === 'new' ? identifier.trim() : walked && seen?.facts.exists ? lastOf(seen.path) : ''
	);
	/** The workspace's directory; '' while it is not known. */
	const place = $derived(
		mode === 'new'
			? id && directory.trim() && joinDir(directory.trim(), id)
			: walked
				? directory.trim()
				: ''
	);

	$effect(() => {
		if (!open) return;
		untrack(() => {
			mode = 'new';
			[name, identifier, error, unseen] = ['', '', '', ''];
			[named, identified, choosing] = [false, false, false];
			[done, check, checked, said] = [null, null, '', {}];
			on = '';
			void workspaces.load().then(() => {
				const names = hosts.map((h) => h.value);
				on = firstHost(names, live.here, workspaces.cards);
				start();
			});
		});
	});

	/** The directory as it is offered for the mode picked. */
	function start() {
		walked = false;
		said = {};
		directory = besideOthers(workspaces.cards, on);
	}

	// each follows the one before it until the owner writes it: the
	// identifier the name, and the name of an existing directory's workspace
	// that directory's
	$effect(() => {
		if (mode === 'existing' && !named) name = id;
	});
	$effect(() => {
		if (!identified) identifier = identifierOf(name);
	});

	const wanted = $derived(on && place ? `${on}\n${place}` : '');
	$effect(() => {
		const key = wanted;
		if (!open || !key) return;
		let stale = false;
		const timer = setTimeout(async () => {
			const [host, dir] = key.split('\n');
			try {
				const found = await checkWorkspace({ on: host, directory: dir });
				if (stale) return;
				check = found;
				if (checked !== key) {
					// NOTE: what was said of a directory was said of the one that was there
					const kept = Object.entries(said).filter(([, s]) => s === 'skip');
					said = Object.fromEntries(kept);
				}
				checked = key;
			} catch (e) {
				if (stale) return;
				if (e instanceof Unauthorized) live.needToken = true;
				else error = (e as Error).message;
			}
		}, CHECK_AFTER_MS);
		return () => {
			stale = true;
			clearTimeout(timer);
		};
	});

	const wrongName = $derived(name.trim() ? nameProblem(name, workspaces.cards) : '');
	const wrongId = $derived(
		mode === 'new' && (name.trim() || id)
			? (id === name.trim() && wrongName) || identifierProblem(id, workspaces.cards)
			: ''
	);
	const asked = $derived(checked === wanted && check !== null);
	/** What stands in the way of the directory; '' while nothing was picked. */
	const wrongPlace = $derived.by(() => {
		if (!wanted) return '';
		if (mode === 'existing') {
			if (unseen) return sentence(unseen);
			if (seen && !seen.facts.exists) return `${on} has no such directory.`;
			if (seen?.problem) return sentence(seen.problem);
			if (id && directoryProblem(id, workspaces.cards)) {
				return directoryProblem(id, workspaces.cards);
			}
		}
		if (!asked) return '';
		return sentence(check?.directory ?? (wrongId ? '' : (check?.identifier ?? '')));
	});
	const rows = $derived(
		wanted && check && !wrongPlace && !wrongId
			? newRows(check.machines, mode === 'existing' ? on : '', on, said)
			: []
	);
	const blocked = $derived.by(() => {
		if (!hosts.length) return 'No machine is connected.';
		if (mode === 'existing' && !walked) return 'Pick the directory first.';
		if (!name.trim()) return 'Give it a name.';
		if (wrongName || wrongId || wrongPlace) return ' ';
		if (!asked) return 'Asking the machines…';
		return rowsProblem(rows, check?.machines ?? []);
	});

	async function submit() {
		if (blocked || busy) return;
		busy = true;
		error = '';
		try {
			const made = await createWorkspace({
				name: name.trim(),
				on,
				directory: place,
				machines: Object.fromEntries(rows.flatMap((r) => (r.body ? [[r.host, r.body]] : []))),
				projects: mode === 'existing' ? picks : undefined
			});
			void workspaces.load();
			void projects.reload();
			if (made.sessions || made.notes || made.machines.some((m) => m.problem)) done = made;
			else await go(made.id);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	async function go(to: string) {
		open = false;
		await goto(projectHref(to));
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content
		class="flex max-h-[min(92dvh,56rem)] w-[min(96vw,42rem)] flex-col gap-4 overflow-y-auto sm:max-w-none"
		data-testid="new-workspace"
	>
		<Dialog.Header>
			<Dialog.Title>{done ? `${done.name} is a workspace` : 'New workspace'}</Dialog.Title>
			<Dialog.Description>
				{#if done}
					What came of it on your machines:
				{:else}
					A directory that holds projects. Its sessions share notes, issues and reports, and see
					nothing of the other workspaces.
				{/if}
			</Dialog.Description>
		</Dialog.Header>
		{#if done}
			<div class="flex flex-col gap-3 text-sm" data-testid="new-workspace-done">
				<ul class="divide-y rounded-lg border">
					{#each done.machines as m (m.host)}
						<li class="flex flex-wrap gap-x-2 px-3 py-2">
							<span class="font-medium">{m.host}</span>
							<span class={m.problem ? 'text-destructive' : 'text-muted-foreground'}
								>{m.problem ? `not there: ${m.problem}` : (m.done ?? 'has it')}</span
							>
						</li>
					{/each}
				</ul>
				{#if done.sessions}
					<p>{plural(done.sessions, 'past session')} that ran there belong to it now.</p>
				{/if}
				{#if done.notes}
					<p>{plural(done.notes, 'note')} the hub still had under {done.id} are in it.</p>
				{/if}
				<Dialog.Footer>
					{#if done.machines.some((m) => m.problem)}
						<Button variant="outline" href="/workspaces#{done.id}" onclick={() => (open = false)}
							>See its machines</Button
						>
					{/if}
					<Button onclick={() => done && go(done.id)}>Open {done.name}</Button>
				</Dialog.Footer>
			</div>
		{:else}
			<form
				class="flex flex-col gap-4"
				onsubmit={(e) => {
					e.preventDefault();
					void submit();
				}}
			>
				<fieldset class="flex flex-wrap gap-x-5 gap-y-1 text-sm" data-testid="new-workspace-mode">
					<legend class="sr-only">What becomes the workspace</legend>
					<label class="flex items-center gap-2">
						<input type="radio" name="{uid}-mode" value="new" bind:group={mode} onchange={start} />
						New directory
					</label>
					<label class="flex items-center gap-2">
						<input
							type="radio"
							name="{uid}-mode"
							value="existing"
							bind:group={mode}
							onchange={start}
						/>
						Existing directory
					</label>
				</fieldset>
				{#if mode === 'existing'}{@render directoryField()}{/if}
				{@render nameField()}
				{#if mode === 'new'}{@render directoryField()}{/if}
				{#if wanted && !wrongPlace && !wrongId}
					<section class="flex flex-col gap-1.5">
						<h3 class="text-sm">On your machines</h3>
						{#if rows.length}
							<NewWorkspaceMachines
								{id}
								start={parentDir(place) ?? '~'}
								{rows}
								bind:said
								stale={!asked}
							/>
						{:else}
							<p class="text-xs text-muted-foreground">Asking the machines…</p>
						{/if}
					</section>
				{/if}
				{#if error}<p class="text-sm text-destructive" role="alert">{sentence(error)}</p>{/if}
				<Dialog.Footer
					class="sticky -bottom-4 z-10 bg-[color-mix(in_oklab,var(--muted)_50%,var(--popover))] sm:items-center"
				>
					{#if blocked.trim()}<span
							class="order-last mr-auto text-xs text-muted-foreground sm:order-none"
							data-testid="new-workspace-blocked">{blocked}</span
						>{/if}
					<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
					<Button type="submit" disabled={blocked !== '' || busy} {...workspaces.off}
						>{busy ? 'Making it…' : 'Make workspace'}</Button
					>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>

{#snippet directoryField()}
	<div class="flex flex-col gap-1 text-sm">
		<span class="flex flex-wrap items-center gap-x-2 gap-y-1">
			{mode === 'new' ? 'In' : 'Directory'}
			{#if hosts.length > 1 && (mode === 'existing' || choosing)}
				<span
					class="ml-auto flex items-center gap-1.5 text-xs whitespace-nowrap text-muted-foreground"
				>
					Looking at
					<SmartSelect label="Machine" bind:value={on} options={hosts} onchange={() => start()} />
				</span>
			{/if}
		</span>
		{#if on}
			<DirectoryPicker
				host={on}
				bind:value={directory}
				bind:seen
				bind:picks
				bind:browsing={choosing}
				ticks={mode === 'existing'}
				folded={mode === 'new'}
				label={mode === 'new' ? 'In' : 'Directory'}
				onfail={(why) => (unseen = why)}
				describedby="{uid}-dir"
				onwalk={() => (walked = true)}
			/>
		{/if}
		<span
			id="{uid}-dir"
			class="text-xs text-muted-foreground"
			data-testid="new-workspace-directory"
		>
			{#if !hosts.length}
				<span class="text-destructive">No machine is connected.</span>
			{:else if wrongPlace}
				<span class="text-destructive">{wrongPlace}</span>
			{:else if mode === 'new'}
				{#if place && !wrongId}
					The workspace is <span class="font-mono break-all text-foreground">{place}</span>, in the
					same place on every machine.
				{:else}
					The directory the workspace's own one is made in.
				{/if}
			{:else if walked && seen?.facts.exists}
				Taken as it is, nothing in it is changed.
				{seen.facts.directories.length
					? `${plural(picks.length, 'directory', 'directories')} ticked to become ${picks.length === 1 ? 'a project' : 'projects'}; the rest can be added later.`
					: ''}
			{:else}
				Go to the directory that holds the projects, or type its path.
			{/if}
		</span>
	</div>
{/snippet}

{#snippet nameField()}
	<div class="grid gap-x-3 gap-y-3 text-sm sm:grid-cols-2">
		<label class="flex flex-col gap-1">
			Name
			<Input
				bind:value={name}
				oninput={() => (named = name.trim() !== '')}
				placeholder="Clients"
				autocomplete="off"
				aria-invalid={wrongName !== ''}
				aria-describedby="{uid}-name"
			/>
			<span
				id="{uid}-name"
				class="text-xs {wrongName ? 'text-destructive' : 'text-muted-foreground'}"
				data-testid="new-workspace-name">{wrongName || 'Any text; you can change it later.'}</span
			>
		</label>
		{#if mode === 'new'}
			<label class="flex flex-col gap-1">
				Identifier and directory
				<Input
					bind:value={identifier}
					oninput={() => (identified = identifier.trim() !== '')}
					class="font-mono"
					placeholder="clients"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					aria-invalid={wrongId !== ''}
					aria-describedby="{uid}-id"
				/>
				<span
					id="{uid}-id"
					class="text-xs {wrongId && wrongId !== wrongName
						? 'text-destructive'
						: 'text-muted-foreground'}"
					data-testid="new-workspace-identifier"
					>{wrongId && wrongId !== wrongName
						? wrongId
						: 'The same on every machine. It never changes.'}</span
				>
			</label>
		{:else}
			<div class="flex flex-col gap-1">
				Identifier
				<span
					class="flex h-9 items-center truncate rounded-md border border-dashed px-3 font-mono {id
						? ''
						: 'text-muted-foreground'}"
					data-testid="new-workspace-identifier">{id || '—'}</span
				>
				<span class="text-xs text-muted-foreground"
					>The directory's name, on every machine. It never changes.</span
				>
			</div>
		{/if}
	</div>
{/snippet}
