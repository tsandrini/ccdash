<script lang="ts">
	// Projects › New project: a new directory with an empty git repository,
	// or a directory a machine has already, added as it is; private from the
	// start when asked. Every machine that has the workspace is asked about
	// the name while it is typed: what it has there, whether it makes one,
	// and whether its files come with the workspace sync. A removed project
	// is offered to be restored instead.
	import { goto } from '$app/navigation';
	import { Unauthorized } from '#lib/api/client.js';
	import {
		checkProject,
		createProject,
		fetchDirectories,
		fetchTargets,
		restoreProject,
		type LaunchTarget
	} from '#lib/api/index.js';
	import type { Directory, MadeProject, ProjectCheck } from '#lib/api/types.js';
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
		makerOf,
		projectRows,
		projectRowsProblem,
		type ProjectSay
	} from '#lib/project-machines.js';
	import { candidates, PROJECT_NAME } from '#lib/project-registry.js';
	import { projects } from '#lib/projects.svelte.js';
	import { sentence } from '#lib/workspace-registry.js';
	import NewProjectMachines from './NewProjectMachines.svelte';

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
	const CHECK_AFTER_MS = 250;

	let targets = $state<LaunchTarget[] | null>(null);
	let mode = $state<'new' | 'existing'>('new');
	let ws = $state('');
	/** The machine an existing directory is looked for on. */
	let host = $state('');
	let name = $state('');
	/** The machine's directories under the workspace; null while they are asked for. */
	let directories = $state<Directory[] | null>(null);
	/** How many more it has whose names can be no project's. */
	let unfit = $state(0);
	let dir = $state('');
	let check = $state<ProjectCheck | null>(null);
	/** What `check` is of. */
	let checked = $state('');
	/** The machine that makes it unless the owner says otherwise. */
	let maker = $state('');
	let said = $state<Record<string, ProjectSay>>({});
	/** It is made, and not on every machine that was to. */
	let done = $state<MadeProject | null>(null);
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
		[check, checked, said, done] = [null, '', {}, null];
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
	// the machine's directories, asked again whenever the place changes
	$effect(() => {
		if (!open || !ws || !host || mode !== 'existing') return;
		const [w, h] = [ws, host];
		directories = null;
		fetchDirectories(w, h)
			.then((found) => {
				if (w !== ws || h !== host) return;
				directories = found.directories;
				unfit = found.unfit;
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

	/** The name asked about: the one typed, or the directory picked. */
	const wanted = $derived(mode === 'new' ? name.trim() : dir);
	const invalid = $derived(wanted !== '' && !PROJECT_NAME.test(wanted));
	const key = $derived(
		ws && wanted && !invalid && !restoring
			? [ws, wanted, mode === 'new' ? '' : host].join('\n')
			: ''
	);
	$effect(() => {
		const of = key;
		if (!open || !of) return;
		let stale = false;
		const timer = setTimeout(async () => {
			const [w, n, on] = of.split('\n');
			try {
				const found = await checkProject(w, n, on || undefined);
				if (stale) return;
				// NOTE: what was said was said of another name's directories
				if (checked !== of) said = {};
				// NOTE: picked with the answer: `live.here` may come later, and must
				// not move a tick the owner has seen
				[check, checked, maker] = [found, of, makerOf(found.machines, live.here)];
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
	const asked = $derived(checked === key && check !== null);
	/** How the name stands, once the hub has said. */
	const standing = $derived(asked ? check?.standing : undefined);
	const taken = $derived(mode === 'new' && (standing === 'listed' || standing === 'removed'));
	const rows = $derived(
		key && check && !check.problem && !taken
			? projectRows(check.machines, mode === 'existing' ? host : '', maker, said)
			: []
	);
	const blocked = $derived.by(() => {
		if (restoring) return '';
		if (!wanted) return mode === 'new' ? 'Give it a name.' : 'Pick a directory.';
		if (invalid || taken || (asked && check?.problem)) return ' ';
		return asked ? projectRowsProblem(rows) : 'Asking the machines…';
	});

	/** Turns to "Existing directory" with the removed project typed picked. */
	function pickRemoved(on: string) {
		[host, dir, mode, error] = [on, name.trim(), 'existing', ''];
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
		if (blocked || !ws || busy) return;
		busy = true;
		error = '';
		const project = wanted;
		try {
			if (restoring) {
				await restoreProject(ws, project, { notes: withNotes });
			} else {
				const made = await createProject({
					workspace: ws,
					name: project,
					machines: Object.fromEntries(rows.flatMap((r) => (r.body ? [[r.host, r.body]] : []))),
					private: makePrivate || undefined
				});
				if (made.machines.some((m) => m.problem)) done = made;
			}
			void projects.reload();
			if (!done) await go();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	/** To the project, or to the list where this device does not show it. */
	async function go() {
		const [to, hidden] = [projectHref(ws, wanted), makePrivate && !restoring && !privacy.shown];
		open = false;
		if (hidden) await privacy.load();
		await goto(hidden ? '/projects' : to);
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content
		class="flex max-h-[min(92dvh,56rem)] w-[min(96vw,42rem)] flex-col gap-4 overflow-y-auto sm:max-w-none"
		data-testid="new-project"
	>
		<Dialog.Header>
			<Dialog.Title>{done ? `${done.name} is a project` : 'New project'}</Dialog.Title>
			<Dialog.Description>
				{#if done}
					Not every machine made it:
				{:else if mode === 'new'}
					A directory in the workspace with an empty git repository (<code class="font-mono"
						>git init</code
					>, no commit). Sessions then start in it and file their notes under it.
				{:else}
					A directory in the workspace becomes a project as it is: nothing is made or changed in it.
					Sessions then start in it and file their notes under it.
				{/if}
			</Dialog.Description>
		</Dialog.Header>
		{#if done}
			<ul class="divide-y rounded-lg border text-sm" data-testid="new-project-done">
				{#each done.machines as m (m.host)}
					<li class="flex flex-wrap gap-x-2 px-3 py-2">
						<span class="font-medium">{m.host}</span>
						<span class={m.problem ? 'text-destructive' : 'text-muted-foreground'}
							>{m.problem ? `not there: ${m.problem}` : (m.done ?? 'has it')}</span
						>
					</li>
				{/each}
			</ul>
			<Dialog.Footer><Button onclick={go}>Open {done.name}</Button></Dialog.Footer>
		{:else}
			<form
				class="flex flex-col gap-4"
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
				<div class="grid gap-3 sm:grid-cols-2">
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
					{#if mode === 'new'}{@render nameField()}{:else}{@render directoryField()}{/if}
				</div>
				{#if key && !taken && !(asked && check?.problem)}
					<NewProjectMachines
						{ws}
						existing={mode === 'existing'}
						machines={check?.machines ?? []}
						without={check?.without ?? []}
						{rows}
						bind:said
						stale={!asked}
					/>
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
				{#if error}<p class="text-sm text-destructive" role="alert">{sentence(error)}</p>{/if}
				<Dialog.Footer
					class="sticky -bottom-4 z-10 bg-[color-mix(in_oklab,var(--muted)_50%,var(--popover))] sm:items-center"
				>
					{#if blocked.trim()}<span
							class="order-last mr-auto text-xs text-muted-foreground sm:order-none"
							data-testid="new-project-blocked">{blocked}</span
						>{/if}
					<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
					<Button type="submit" disabled={blocked !== '' || busy} needs="projects:manage"
						>{restoring ? 'Restore it' : mode === 'new' ? 'Make it' : 'Add it'}</Button
					>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>

{#snippet nameField()}
	<label class="flex flex-col gap-1 text-sm">
		Name
		<Input
			bind:value={name}
			class="font-mono"
			placeholder="my-project"
			autocomplete="off"
			autocapitalize="off"
			spellcheck={false}
			aria-invalid={invalid || taken || Boolean(asked && check?.problem)}
			aria-describedby="{uid}-name"
		/>
		<span id="{uid}-name" class="text-xs text-muted-foreground" data-testid="new-project-name">
			{#if invalid}
				<span class="text-destructive"
					>Letters, digits, '.', '_' and '-', not starting with '.' or '-'.</span
				>
			{:else if asked && check?.problem}
				<span class="text-destructive">{sentence(check.problem)}</span>
			{:else if standing === 'listed'}
				<span class="text-destructive">{live.wsName(ws)} has a project {wanted} already.</span>
				<a
					class="underline underline-offset-2"
					href={projectHref(ws, wanted)}
					onclick={() => (open = false)}>Open it</a
				>
			{:else if standing === 'removed'}
				{@const holder = check?.machines.find((m) => m.state === 'there' && m.connected)?.host}
				<span class="text-destructive"
					>{wanted} is a removed project of {live.wsName(ws)}: it is restored, not made again.</span
				>
				{#if holder}
					<button
						type="button"
						class="underline underline-offset-2"
						onclick={() => pickRemoved(holder)}>Restore it</button
					>
				{:else}
					Restore it under Removed on Projects.
				{/if}
			{:else}
				The directory's name too, the same on every machine.
			{/if}
		</span>
	</label>
{/snippet}

{#snippet directoryField()}
	<div class="flex flex-col gap-1 text-sm">
		<span class="flex min-h-5 items-center gap-2">
			Directory
			{#if hosts.length > 1}
				<span
					class="ml-auto flex items-center gap-1.5 text-xs whitespace-nowrap text-muted-foreground"
				>
					Looking at
					<SmartSelect label="Machine" bind:value={host} options={hosts} disabled={!targets} />
				</span>
			{/if}
		</span>
		<SmartSelect
			label="Directory"
			bind:value={dir}
			options={offered}
			placeholder={directories === null ? 'Asking the machine…' : 'Pick a directory'}
			searchPlaceholder="Type to filter the directories"
			empty="No such directory."
			disabled={!offered.length}
		/>
		<span class="text-xs text-muted-foreground" data-testid="new-project-directory">
			{#if restoring}
				{dir} was a project and was removed: it is restored, not added anew.
			{:else if directories !== null && !offered.length}
				Every directory of {live.wsName(ws)} on {host} is a project already.
			{:else}
				The directories on {host || 'the machine'} that are no project.
			{/if}
			{#if unfit}
				{plural(unfit, 'more has', 'more have')} a name that can be no project's (a space in it): rename
				{unfit === 1 ? 'it' : 'them'} first.
			{/if}
		</span>
	</div>
{/snippet}
