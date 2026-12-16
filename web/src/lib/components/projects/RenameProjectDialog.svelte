<script lang="ts">
	// Renaming a project: its directory on every machine (worktrees
	// repaired), the workspace sync's unit, and its notes, settings and
	// sessions. The machines are looked at first; a session working in it
	// stops it.
	import { goto } from '$app/navigation';
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchRemoval, renameProject, type RemovalView, type Renamed } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';

	let {
		open = $bindable(false),
		ws,
		project
	}: { open?: boolean; ws: string; project: string } = $props();

	let view = $state<RemovalView | null>(null);
	let loadError = $state('');
	let to = $state('');
	let busy = $state(false);
	let error = $state('');
	let done = $state<Renamed | null>(null);

	/** One plain directory name, as the hub takes it. */
	const NAME = /^[A-Za-z0-9_][A-Za-z0-9._-]{0,99}$/;

	$effect(() => {
		if (!open) return;
		view = null;
		loadError = '';
		to = project;
		error = '';
		done = null;
		fetchRemoval(ws, project)
			.then((v) => (view = v))
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else loadError = (e as Error).message;
			});
	});

	const name = $derived(to.trim());
	const holders = $derived((view?.machines ?? []).filter((m) => m.facts?.exists));
	const offline = $derived((view?.machines ?? []).filter((m) => !m.connected));
	const blocked = $derived(
		!view
			? 'Looking at the machines…'
			: view.sessions.length
				? `${plural(view.sessions.length, 'session')} work in ${project}: stop them first.`
				: !NAME.test(name)
					? "Letters, digits, '.', '_' and '-', not starting with '.' or '-'."
					: name === project
						? 'Type the new name.'
						: view.projects.includes(name)
							? `${ws} has a project ${name} already.`
							: ''
	);

	async function rename() {
		if (blocked) return;
		busy = true;
		error = '';
		try {
			done = await renameProject(ws, project, name);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="sm:max-w-lg" data-testid="rename-project">
		<Dialog.Header>
			<Dialog.Title>Rename {project}</Dialog.Title>
			<Dialog.Description>
				Its directory on every machine (worktrees repaired), and its notes, settings and sessions in
				ccdash.
			</Dialog.Description>
		</Dialog.Header>
		{#if done}
			<div class="flex flex-col gap-2 text-sm" data-testid="rename-done">
				<p class="font-medium">{project} is {name} now.</p>
				{#each done.directories as [machine, said] (machine)}
					<p><span class="font-medium">{machine}</span>: {said}</p>
				{/each}
				{#if done.pending.length}
					<p class="text-warning">Still to move when they come back: {done.pending.join(', ')}.</p>
				{/if}
				{#if done.units}
					<p class="text-muted-foreground">
						The workspace sync carries it as {done.units[1]}: one machine seeds it, the others adopt
						it by themselves.
					</p>
				{/if}
				<Dialog.Footer>
					<Button
						onclick={() => {
							open = false;
							void goto(projectHref(ws, name));
						}}>To {name}</Button
					>
				</Dialog.Footer>
			</div>
		{:else if loadError}
			<p class="text-sm text-destructive" role="alert">{loadError}</p>
		{:else}
			<form
				class="flex flex-col gap-3"
				onsubmit={(e) => {
					e.preventDefault();
					void rename();
				}}
			>
				<label class="flex flex-col gap-1 text-sm">
					<span>New name</span>
					<Input bind:value={to} autocomplete="off" spellcheck={false} />
				</label>
				{#if view}
					<ul class="flex flex-col gap-0.5 text-xs text-muted-foreground">
						{#each holders as m (m.host)}<li>{m.host}: its directory moves</li>{/each}
						{#each offline as m (m.host)}<li>{m.host}: offline, moves when it comes back</li>{/each}
						{#if !holders.length && !offline.length}<li>
								No machine has its directory: only the name in ccdash changes.
							</li>{/if}
					</ul>
					<p class="text-xs text-muted-foreground">
						{view.unit
							? 'The workspace sync carries it anew under the new name and forgets the old once every machine moved. '
							: ''}Claude Code's past transcripts keep the old directory: Sessions › Past shows them
						under the new name, <code class="font-mono">claude --resume</code> lists them from the old
						one.
					</p>
				{/if}
				{#if view?.sessions.length}
					<ul class="list-disc pl-5 text-sm">
						{#each view.sessions as s (s.id)}
							<li>
								<a class="underline" href="/sessions/{s.id}">{s.title ?? s.id.slice(0, 8)}</a> on
								{s.host}
							</li>
						{/each}
					</ul>
				{/if}
				{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
				<Dialog.Footer class="items-center">
					{#if blocked}<span class="mr-auto text-xs text-muted-foreground">{blocked}</span>{/if}
					<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
					<Button type="submit" disabled={!!blocked || busy} needs="projects:manage">Rename</Button>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>
