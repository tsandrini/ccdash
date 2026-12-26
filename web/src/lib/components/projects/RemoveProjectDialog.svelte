<script lang="ts">
	// Removing a project, with every choice in view: what happens to its
	// notes, where its directory goes, archives to take first, and what
	// each machine would lose. Nothing happens until the project's name is
	// typed; a session working in it, or work at stake that was not
	// accepted, stops it.
	import { goto } from '$app/navigation';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import { Unauthorized } from '#lib/api/client.js';
	import {
		fetchRemoval,
		projectArchive,
		removeProject,
		type RemovalView,
		type Removed
	} from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { fmtBytes, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';

	let {
		open = $bindable(false),
		ws,
		project
	}: { open?: boolean; ws: string; project: string } = $props();

	let view = $state<RemovalView | null>(null);
	let loadError = $state('');
	let notes = $state<'archive' | 'move' | 'root' | 'delete'>('archive');
	let moveTo = $state('');
	let directory = $state<'keep' | 'here' | 'everywhere'>('keep');
	let host = $state('');
	let force = $state(false);
	let typed = $state('');
	let busy = $state(false);
	let error = $state('');
	let done = $state<Removed | null>(null);
	let saving = $state<'notes' | 'bundle' | null>(null);

	$effect(() => {
		if (!open) return;
		view = null;
		loadError = '';
		notes = 'archive';
		moveTo = '';
		directory = 'keep';
		force = false;
		typed = '';
		error = '';
		done = null;
		fetchRemoval(ws, project)
			.then((v) => {
				view = v;
				host = v.machines.find((m) => m.facts?.exists)?.host ?? '';
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else loadError = (e as Error).message;
			});
	});

	const noteTotal = $derived(Object.values(view?.notes ?? {}).reduce((a, b) => a + b, 0));
	const holders = $derived((view?.machines ?? []).filter((m) => m.facts?.exists));
	/** The machines the chosen directory action deletes on. */
	const targets = $derived(
		directory === 'everywhere'
			? (view?.machines ?? [])
			: directory === 'here'
				? (view?.machines ?? []).filter((m) => m.host === host)
				: []
	);
	const stake = $derived(targets.flatMap((m) => m.at_stake.map((s) => `${m.host}: ${s}`)));
	const offline = $derived(targets.filter((m) => !m.connected).map((m) => m.host));
	const blocked = $derived(
		!view
			? 'Looking at the machines…'
			: view.sessions.length
				? `${plural(view.sessions.length, 'session')} work in ${project}: stop them first.`
				: notes === 'move' && !moveTo
					? 'Pick the project the notes move to.'
					: directory === 'here' && !host
						? 'Pick the machine whose directory goes.'
						: stake.length && !force
							? 'Accept that the work at stake goes with it.'
							: typed.trim() !== project
								? `Type ${project} to remove it.`
								: ''
	);

	async function save(what: 'notes' | 'bundle') {
		saving = what;
		error = '';
		try {
			const blob = await projectArchive(ws, project, what);
			const a = document.createElement('a');
			a.href = URL.createObjectURL(blob);
			a.download = what === 'notes' ? `${project}-notes.zip` : `${project}.bundle`;
			a.click();
			URL.revokeObjectURL(a.href);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			saving = null;
		}
	}

	async function remove() {
		if (blocked) return;
		busy = true;
		error = '';
		try {
			done = await removeProject(ws, project, {
				confirm: typed.trim(),
				notes:
					notes === 'move'
						? { action: 'move', to: moveTo }
						: notes === 'root'
							? { action: 'move', to: null }
							: { action: notes },
				directory: directory === 'here' ? { where: 'here', host } : { where: directory },
				force
			});
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content
		class="flex max-h-[min(92dvh,52rem)] w-[min(96vw,44rem)] flex-col gap-4 overflow-y-auto sm:max-w-none"
		data-testid="remove-project"
	>
		<Dialog.Header>
			<Dialog.Title>Remove {project}</Dialog.Title>
			<Dialog.Description>
				From the workspace {live.wsName(ws)}: its notes, its settings and, if you choose, its
				directory. What is deleted cannot be brought back; take the archives first.
			</Dialog.Description>
		</Dialog.Header>

		{#if done}
			<div class="flex flex-col gap-2 text-sm" data-testid="remove-done">
				<p class="font-medium">{project} is removed.</p>
				<p>
					{plural(done.notes, 'note')}
					{notes === 'delete' ? 'deleted' : notes === 'archive' ? 'archived' : 'moved'}.
				</p>
				{#each done.directories as [machine, said] (machine)}
					<p><span class="font-medium">{machine}</span>: {said}</p>
				{/each}
				{#if done.pending.length}
					<p class="text-warning">
						Still to delete when they come back: {done.pending.join(', ')}.
					</p>
				{/if}
				<Dialog.Footer>
					<Button
						onclick={() => {
							open = false;
							void goto('/projects');
						}}>To the projects</Button
					>
				</Dialog.Footer>
			</div>
		{:else if loadError}
			<p class="text-sm text-destructive" role="alert">{loadError}</p>
		{:else if !view}
			<p class="text-sm text-muted-foreground">Asking the machines what {project} holds…</p>
		{:else}
			{#if view.sessions.length}
				<section class="rounded-lg border border-destructive/50 bg-destructive/5 p-3 text-sm">
					<p class="font-medium">Sessions work in {project}:</p>
					<ul class="list-disc pl-5">
						{#each view.sessions as s (s.id)}
							<li>
								<a class="underline" href="/sessions/{s.id}">{s.title ?? s.id.slice(0, 8)}</a> on
								{s.host}
							</li>
						{/each}
					</ul>
					<p class="text-muted-foreground">Stop them, then remove it.</p>
				</section>
			{/if}

			<section class="flex flex-col gap-2">
				<h3 class="text-sm font-semibold">
					Notes <span class="font-normal text-muted-foreground"
						>({plural(noteTotal, 'note')}{noteTotal
							? `: ${Object.entries(view.notes)
									.map(([k, n]) => `${n} ${k}`)
									.join(', ')}`
							: ''})</span
					>
				</h3>
				{#each [['archive', 'Archive them', 'Kept under its name, retired: searchable, off the board, never given to a session.'], ['move', 'Move them to another project', ''], ['root', 'Make them workspace-wide', 'They lose the project and belong to the whole workspace.'], ['delete', 'Delete them', 'Gone for good, reports with their files.']] as [value, label, help] (value)}
					<label class="flex items-start gap-2 text-sm">
						<input type="radio" name="notes" {value} bind:group={notes} class="mt-1" />
						<span class="flex flex-col">
							<span>{label}</span>
							{#if help}<span class="text-xs text-muted-foreground">{help}</span>{/if}
						</span>
					</label>
				{/each}
				{#if notes === 'move'}
					<SmartSelect
						label="Project to move the notes to"
						bind:value={moveTo}
						options={view.projects.map((p) => ({ value: p, label: p }))}
						placeholder="Pick a project"
						class="ml-6 max-w-xs"
					/>
				{/if}
			</section>

			<section class="flex flex-col gap-2">
				<h3 class="text-sm font-semibold">Directory</h3>
				<label class="flex items-start gap-2 text-sm">
					<input type="radio" name="dir" value="keep" bind:group={directory} class="mt-1" />
					<span>Keep it on every machine</span>
				</label>
				<label class="flex items-start gap-2 text-sm">
					<input
						type="radio"
						name="dir"
						value="here"
						bind:group={directory}
						class="mt-1"
						disabled={!holders.length}
					/>
					<span class="flex flex-col gap-1">
						<span>Delete it on one machine</span>
						{#if directory === 'here'}
							<SmartSelect
								label="Machine"
								bind:value={host}
								options={holders.map((m) => ({ value: m.host, label: m.host }))}
								class="max-w-xs"
							/>
						{/if}
					</span>
				</label>
				<label class="flex items-start gap-2 text-sm">
					<input type="radio" name="dir" value="everywhere" bind:group={directory} class="mt-1" />
					<span class="flex flex-col">
						<span>Delete it everywhere</span>
						<span class="text-xs text-muted-foreground">
							On every machine of {ws} (an offline one when it comes back){view.unit
								? `, and the workspace sync's copy of ${view.unit} on the hub`
								: ''}.
						</span>
					</span>
				</label>
				<table class="w-full text-xs">
					<thead class="text-left text-muted-foreground">
						<tr><th class="py-1">Machine</th><th>Directory</th><th>At stake</th></tr>
					</thead>
					<tbody>
						{#each view.machines as m (m.host)}
							<tr class="border-t align-top">
								<td class="py-1 pr-2 font-medium">{m.host}</td>
								<td class="pr-2">
									{#if m.error}
										<span class="text-muted-foreground">{m.error}</span>
									{:else if !m.facts?.exists}
										<span class="text-muted-foreground">none</span>
									{:else}
										{fmtBytes(m.facts.bytes)}, {plural(m.facts.files, 'file')}{m.facts.branch
											? `, on ${m.facts.branch}`
											: ''}{m.facts.git ? '' : ', no git repository'}
									{/if}
								</td>
								<td class={m.at_stake.length ? 'text-warning' : 'text-muted-foreground'}>
									{m.at_stake.length ? m.at_stake.join(', ') : m.facts?.exists ? 'nothing' : ''}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
				{#if view.pending.length}
					<p class="text-xs text-warning">
						An earlier removal still waits for: {view.pending
							.map(([h, why]) => (why ? `${h} (${why})` : h))
							.join(', ')}.
					</p>
				{/if}
				{#if offline.length}
					<p class="text-xs text-muted-foreground">
						{offline.join(', ')}
						{offline.length === 1 ? 'is' : 'are'} offline: what it holds is not known; its directory goes
						when it comes back, under the same choice below.
					</p>
				{/if}
				{#if stake.length || (directory === 'everywhere' && offline.length)}
					<label class="flex items-start gap-2 text-sm">
						<Checkbox bind:checked={force} class="mt-0.5" aria-label="Delete the work at stake" />
						<span>
							Delete it anyway{stake.length ? `: ${stake.join('; ')}` : ''}{offline.length
								? `${stake.length ? ', and' : ':'} whatever the offline machines hold`
								: ''}.
						</span>
					</label>
				{/if}
			</section>

			<section class="flex flex-col gap-2">
				<h3 class="text-sm font-semibold">Archives first</h3>
				<div class="flex flex-wrap gap-2">
					<Button
						variant="outline"
						size="sm"
						disabled={!noteTotal || saving !== null}
						onclick={() => save('notes')}
					>
						<DownloadIcon /> The notes (.zip)
					</Button>
					<Button
						variant="outline"
						size="sm"
						disabled={!view.unit || saving !== null}
						title={view.unit ? '' : 'The hub holds no copy: the workspace sync does not carry it'}
						onclick={() => save('bundle')}
					>
						<DownloadIcon /> The repository (git bundle)
					</Button>
				</div>
			</section>

			<section class="flex flex-col gap-1">
				<label class="flex flex-col gap-1 text-sm">
					<span>Type <span class="font-mono font-medium">{project}</span> to remove it</span>
					<Input bind:value={typed} autocomplete="off" spellcheck={false} />
				</label>
			</section>

			{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
			<Dialog.Footer class="items-center">
				{#if blocked}<span class="mr-auto text-xs text-muted-foreground">{blocked}</span>{/if}
				<Button variant="outline" onclick={() => (open = false)}>Cancel</Button>
				<Button
					variant="destructive"
					disabled={!!blocked || busy}
					needs="projects:manage"
					onclick={remove}
				>
					Remove {project}
				</Button>
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
