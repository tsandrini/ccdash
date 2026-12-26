<script lang="ts">
	// Projects › New project: a new directory with an empty git repository
	// on one machine (the workspace sync carries it to the others), or a
	// directory a machine has already, added as it is; private from the
	// start when asked. A removed project's directory is offered to be
	// restored instead. A new directory's name is checked as it is typed
	// against the names the workspace has: a project, a removed one, a
	// directory on some machine (which is then one click from being added).
	import { goto } from '$app/navigation';
	import { Unauthorized } from '#lib/api/client.js';
	import {
		createProject,
		fetchDirectories,
		fetchTargets,
		restoreProject,
		type LaunchTarget
	} from '#lib/api/index.js';
	import type { Directory, TakenName } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';
	import { privacy } from '#lib/private.svelte.js';
	import {
		candidates,
		checkName,
		hostWith,
		machinesText,
		type NameCheck
	} from '#lib/project-registry.js';
	import { projects } from '#lib/projects.svelte.js';

	let {
		open = $bindable(false),
		workspace = '',
		existing = '',
		machine = ''
	}: {
		open?: boolean;
		workspace?: string;
		/** A directory to add: the dialog opens on "Existing directory" with it picked. */
		existing?: string;
		/** The machine picked at first; without one, the machine this device sits on. */
		machine?: string;
	} = $props();

	const uid = $props.id();
	let targets = $state<LaunchTarget[] | null>(null);
	let mode = $state<'new' | 'existing'>('new');
	let ws = $state('');
	let host = $state('');
	let name = $state('');
	/** The machine's directories under the workspace; null while they are asked for. */
	let directories = $state<Directory[] | null>(null);
	/** The names taken in the workspace, on whichever machine; empty until known. */
	let taken = $state<TakenName[]>([]);
	let dir = $state('');
	let withNotes = $state(true);
	let makePrivate = $state(false);
	let busy = $state(false);
	let error = $state('');

	$effect(() => {
		if (!open) return;
		ws = workspace;
		mode = existing ? 'existing' : 'new';
		name = '';
		dir = existing;
		host = machine;
		withNotes = true;
		makePrivate = false;
		error = '';
		targets = null;
		fetchTargets()
			.then(({ hosts }) => {
				targets = hosts;
				ws ||= hosts.flatMap((h) => h.workspaces.map((w) => w.name))[0] ?? '';
				pickHost();
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else error = (e as Error).message;
			});
	});

	const workspaces = $derived(
		[...new Set((targets ?? []).flatMap((t) => t.workspaces.map((w) => w.name)))].map((w) => ({
			value: w,
			label: live.wsName(w)
		}))
	);
	const hosts = $derived(
		(targets ?? [])
			.filter((t) => t.workspaces.some((w) => w.name === ws))
			.map((t) => ({
				value: t.host,
				label: t.host,
				hint: t.workspaces.find((w) => w.name === ws)?.dir ?? undefined
			}))
	);
	const where = $derived(hosts.find((h) => h.value === host)?.hint);

	// the machine's directories and the workspace's names, asked again
	// whenever the place changes
	$effect(() => {
		if (!open || !ws || !host) return;
		const [w, h] = [ws, host];
		directories = null;
		taken = [];
		fetchDirectories(w, h)
			.then((found) => {
				if (w !== ws || h !== host) return;
				directories = found.directories;
				taken = found.taken;
				if (!found.directories.some((d) => d.name === dir && d.standing !== 'listed')) dir = '';
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else error = (e as Error).message;
				directories = [];
			});
	});

	const removed = $derived(projects.workspace(ws)?.removed ?? []);
	const offered = $derived(candidates(directories ?? [], removed, live.now));
	const picked = $derived((directories ?? []).find((d) => d.name === dir));
	const restoring = $derived(mode === 'existing' && picked?.standing === 'removed');
	const stone = $derived(restoring ? removed.find((r) => r.name === dir) : undefined);

	/** What stands in the way of a new directory of the name typed. */
	const check = $derived<NameCheck>(checkName(name, taken));
	const valid = $derived(mode === 'new' ? check.kind === 'free' : Boolean(picked));

	/** Turns to "Existing directory" with `directory` picked, on a machine that has it. */
	function pickExisting(directory: string, having: string[]) {
		host = hostWith(having, host);
		dir = directory;
		mode = 'existing';
		error = '';
	}

	function pickHost() {
		if (hosts.some((h) => h.value === host)) return;
		host =
			hosts.find((h) => h.value === machine)?.value ??
			hosts.find((h) => h.value === live.here)?.value ??
			hosts[0]?.value ??
			'';
	}

	async function submit() {
		if (!valid || !ws || !host) return;
		busy = true;
		error = '';
		const project = mode === 'new' ? name.trim() : dir;
		try {
			if (restoring) {
				await restoreProject(ws, project, { notes: withNotes });
			} else {
				await createProject({
					workspace: ws,
					name: project,
					host,
					private: makePrivate || undefined,
					existing: mode === 'existing' || undefined
				});
			}
			open = false;
			void projects.reload();
			if (makePrivate && !restoring && !privacy.shown) {
				await privacy.load();
				await goto('/projects');
			} else {
				await goto(projectHref(ws, project));
			}
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="sm:max-w-lg" data-testid="new-project">
		<Dialog.Header>
			<Dialog.Title>New project</Dialog.Title>
			<Dialog.Description>
				{#if mode === 'new'}
					A directory in the workspace with an empty git repository (<code class="font-mono"
						>git init</code
					>, no commit). With the workspace sync on, it reaches the other machines by itself.
				{:else}
					A directory the machine has in the workspace becomes a project as it is: nothing is made
					or changed in it. Sessions then start in it and file their notes under it.
				{/if}
			</Dialog.Description>
		</Dialog.Header>
		<form
			class="flex flex-col gap-3"
			onsubmit={(e) => {
				e.preventDefault();
				void submit();
			}}
		>
			<fieldset class="flex flex-wrap gap-x-5 gap-y-1 text-sm" data-testid="new-project-mode">
				<legend class="sr-only">What becomes the project</legend>
				<label class="flex items-center gap-2">
					<input type="radio" name="{uid}-mode" value="new" bind:group={mode} />
					New directory
				</label>
				<label class="flex items-center gap-2">
					<input type="radio" name="{uid}-mode" value="existing" bind:group={mode} />
					Existing directory
				</label>
			</fieldset>
			<div class="grid grid-cols-2 gap-3">
				<label class="flex flex-col gap-1 text-sm">
					Workspace
					<SmartSelect
						label="Workspace"
						bind:value={ws}
						options={workspaces}
						onchange={pickHost}
						disabled={!targets}
					/>
				</label>
				<label class="flex flex-col gap-1 text-sm">
					Machine
					<SmartSelect label="Machine" bind:value={host} options={hosts} disabled={!targets} />
				</label>
			</div>
			{#if mode === 'new'}
				<label class="flex flex-col gap-1 text-sm">
					Name
					<Input
						bind:value={name}
						placeholder="my-project"
						autocomplete="off"
						spellcheck={false}
						aria-invalid={!['empty', 'free'].includes(check.kind)}
						aria-describedby="{uid}-name"
					/>
					<span
						id="{uid}-name"
						class="text-xs text-muted-foreground"
						data-testid="new-project-name"
					>
						{#if check.kind === 'listed'}
							<span class="text-destructive"
								>{live.wsName(ws)} has a project {name.trim()} already.</span
							>
							<a
								class="underline underline-offset-2"
								href={projectHref(ws, name.trim())}
								onclick={() => (open = false)}>Open it</a
							>
						{:else if check.kind === 'removed'}
							<span class="text-destructive"
								>{name.trim()} is a removed project of {live.wsName(ws)}: it is restored, not made
								again.</span
							>
							{#if check.hosts.length}
								<button
									type="button"
									class="underline underline-offset-2"
									onclick={() => check.kind === 'removed' && pickExisting(name.trim(), check.hosts)}
									>Restore it</button
								>
							{:else}
								Restore it under Removed on Projects.
							{/if}
						{:else if check.kind === 'directory'}
							<span class="text-destructive"
								>{machinesText(check.hosts)}
								{check.hosts.length === 1 ? 'has' : 'have'} a directory {name.trim()} already, which is
								no project yet.</span
							>
							<button
								type="button"
								class="underline underline-offset-2"
								onclick={() => check.kind === 'directory' && pickExisting(name.trim(), check.hosts)}
								>Add that directory</button
							>
						{:else if check.kind === 'invalid'}
							<span class="text-destructive"
								>Letters, digits, '.', '_' and '-', not starting with '.' or '-'.</span
							>
						{:else if where && name.trim()}
							{where}/{name.trim()}
						{:else}
							One directory name.
						{/if}
					</span>
				</label>
			{:else}
				<label class="flex flex-col gap-1 text-sm">
					Directory
					<SmartSelect
						label="Directory"
						bind:value={dir}
						options={offered}
						placeholder={directories === null ? 'Asking the machine…' : 'Pick a directory'}
						searchPlaceholder="Type to filter the directories"
						empty="No such directory."
						disabled={!offered.length}
					/>
					<span class="text-xs text-muted-foreground">
						{#if directories !== null && !offered.length}
							Every directory of {ws} on {host} is a project already.
						{:else if restoring}
							{dir} was a project and was removed: it is restored, not added anew.
						{:else if where && dir}
							{where}/{dir}; the project takes the directory's name.
						{:else}
							The directories of {ws} on {host || 'the machine'} that are no project.
						{/if}
					</span>
				</label>
			{/if}
			{#if restoring}
				{#if stone?.notes}
					<label class="flex items-start gap-2 text-sm">
						<Switch bind:checked={withNotes} aria-label="With its notes" class="mt-0.5" />
						<span class="flex flex-col gap-0.5">
							<span class="font-medium">With its notes</span>
							<span class="text-xs text-muted-foreground">
								The {plural(stone.notes, 'note')} archived at its removal become active again, as far
								as they are still archived.
							</span>
						</span>
					</label>
				{/if}
			{:else}
				<label class="flex items-start gap-2 text-sm">
					<Switch bind:checked={makePrivate} aria-label="Private project" class="mt-0.5" />
					<span class="flex flex-col gap-0.5">
						<span class="font-medium">Private</span>
						<span class="text-xs text-muted-foreground">
							Marked private before it is a project: other projects' sessions never see it{privacy.shown
								? '.'
								: ', and this device shows it only after Shift p.'}
						</span>
					</span>
				</label>
			{/if}
			{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
			<Dialog.Footer>
				<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
				<Button type="submit" disabled={!valid || !host || busy} needs="projects:manage"
					>{restoring ? 'Restore it' : mode === 'new' ? 'Make it' : 'Add it'}</Button
				>
			</Dialog.Footer>
		</form>
	</Dialog.Content>
</Dialog.Root>
