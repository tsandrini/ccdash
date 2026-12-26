<script lang="ts">
	// A new instruction or skill: what it is, where it applies (everywhere,
	// a workspace, or one project of it, which is a `paths` under that
	// project's directory) and its name first, then its text in the editor.
	// Saving makes the entry with a first draft. A page that knows the place
	// already hands it over in the address (`newHref`).
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import { beforeNavigate, goto } from '$app/navigation';
	import { page } from '$app/state';
	import { access } from '#lib/access.svelte.js';
	import type { HarnessFile, HarnessKind, HarnessScope } from '#lib/api/types.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { createHarnessEntry } from '#lib/api/index.js';
	import FilesEditor from '#lib/components/harness/FilesEditor.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect, type Choice } from '#lib/components/ui/smart-select/index.js';
	import {
		EVERYWHERE,
		KIND_HINT,
		KIND_LABEL,
		globsOf,
		mainFile,
		projectOf,
		placeOf,
		refusalText,
		sameFiles,
		starter,
		validName
	} from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projects } from '#lib/projects.svelte.js';
	import { cn } from '#lib/utils.js';

	/** What the page that sent here knows already. */
	const known = page.url.searchParams;
	/** The globs that stand for "this project", as the field is filled. */
	const within = (dir: string) => (dir ? `${dir}/**` : '');

	let kind = $state<HarnessKind>(known.get('kind') === 'skill' ? 'skill' : 'instruction');
	/** A workspace's name, or `EVERYWHERE`. */
	let at = $state(known.get('at') ?? (access.limited ? '' : EVERYWHERE));
	let name = $state('');
	/** The globs it is held to, a comma between. NOTE: the one word on
	 * where in a workspace it applies: the project shown is read from it. */
	let paths = $state(known.get('at') ? within(known.get('project') ?? '') : '');
	let note = $state('');
	/** The fields first, then the text; back to the fields keeps the text. */
	let step = $state<'fields' | 'text'>('fields');
	/** The text, once the fields were set a first time. */
	let files = $state<HarnessFile[] | null>(null);
	/** What `files` started as: the text is the writer's own once it differs. */
	let started = $state<HarnessFile[]>([]);
	/** The kind `files` was started for. */
	let startedAs = $state<HarnessKind>('instruction');
	let error = $state('');
	let busy = $state(false);
	let made = false;

	const A: Record<HarnessKind, string> = { instruction: 'an instruction', skill: 'a skill' };
	const scope = $derived<HarnessScope | null>(
		at === EVERYWHERE ? { at: 'everywhere' } : at ? { at: 'workspace', workspace: at } : null
	);
	const inWorkspace = $derived(at !== '' && at !== EVERYWHERE);
	const globs = $derived(globsOf(paths));
	/** What the project choice shows for globs that lie in no one project. */
	const WIDER = '*';
	/** The project the globs are for: none without globs, `WIDER` for
	 * globs that reach further than one. */
	const project = $derived(globs.length ? (projectOf(globs) ?? WIDER) : '');
	const places = $derived<Choice[]>([
		...(access.limited
			? []
			: [
					{
						value: EVERYWHERE,
						label: 'Everywhere',
						hint: 'every machine, every workspace',
						meta: '~/.claude'
					}
				]),
		...live.workspaces.map((w) => ({
			value: w,
			label: live.wsName(w),
			hint: 'all of it, or one project',
			meta: `${w}/.claude`,
			group: 'A workspace'
		}))
	]);
	const projectChoices = $derived<Choice[]>([
		{ value: '', label: 'All of it', hint: 'whatever Claude works on in the workspace' },
		...(project === WIDER
			? [{ value: WIDER, label: 'The paths below', hint: 'more than one place' }]
			: []),
		...(projects.workspace(at)?.projects ?? []).flatMap((p) =>
			p.project
				? [{ value: p.project, label: p.project, meta: `${p.project}/**`, group: 'One project' }]
				: []
		)
	]);
	/** A directory the hub has no notes of yet. */
	const typedProject = (query: string): Choice | null =>
		/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(query)
			? { value: query, label: query, hint: 'a directory of the workspace', meta: `${query}/**` }
			: null;

	$effect(() => {
		// NOTE: only a workspace the hub has: one from the address may be none, or not this key's
		if (inWorkspace && live.ready && live.workspaces.includes(at)) projects.schedule(at);
	});

	const nameOk = $derived(validName(name));
	const ready = $derived(nameOk && scope !== null);
	const dirty = $derived(files !== null && !sameFiles(files, started));
	/** The text is the writer's: its frontmatter says where it applies, the fields no longer. */
	const own = $derived(files !== null && dirty);

	/** Another place: globs that named a project of the last one go, since
	 * that directory is not there; wider ones were written by hand and stay. */
	function moved() {
		if (!own && project && project !== WIDER) paths = '';
	}

	function pickProject(next: string) {
		if (next !== WIDER) paths = within(next);
	}

	function write() {
		if (!ready) return;
		const kept =
			files !== null &&
			dirty &&
			(kind === startedAs ||
				!confirm(`What you wrote is the text of ${A[startedAs]}. Drop it and start ${A[kind]}?`));
		if (kept && kind !== startedAs) {
			kind = startedAs;
			return;
		}
		if (kept && files) {
			// NOTE: the text is kept; an instruction's one file follows the name
			if (kind === 'instruction' && files.length === 1) {
				files = [{ ...files[0], path: mainFile(kind, name) }];
			}
		} else {
			const fresh = starter(kind, name, paths);
			files = fresh;
			started = fresh;
			startedAs = kind;
		}
		error = '';
		step = 'text';
	}

	$effect(() => {
		// NOTE: a key held to workspaces makes nothing for everywhere; known once the hub has said
		if (access.limited && at === EVERYWHERE) at = '';
		// a workspace from the address that the hub, or this key, does not have
		else if (live.ready && inWorkspace && !live.workspaces.includes(at)) {
			at = '';
			moved();
		}
	});

	async function create() {
		// NOTE: also reached by Ctrl Enter and `:w`, which no button's state holds back
		if (!files || !scope || busy || !access.can('harness:write')) return;
		busy = true;
		error = '';
		try {
			const written = await createHarnessEntry({ kind, scope, name, files, note });
			made = true;
			await goto(`/harness/${written.entry.id}?tab=drafts`);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = refusalText(e);
		} finally {
			busy = false;
		}
	}

	beforeNavigate((navigation) => {
		// NOTE: a sheet opened over the page leaves nothing
		if (made || !dirty || navigation.shallow) return;
		// NOTE: on a reload or a closed tab the browser asks itself, and blocks a `confirm`
		if (navigation.willUnload) return navigation.cancel();
		if (!confirm('What you wrote is not saved. Leave it?')) navigation.cancel();
	});
</script>

<svelte:head>
	<title>New · Harness · ccdash</title>
</svelte:head>

<div class="mx-auto flex max-w-3xl min-w-0 flex-col gap-4 p-3 sm:p-4">
	<a
		href="/harness"
		class="inline-flex w-fit items-center gap-1 text-xs text-muted-foreground hover:text-foreground"
	>
		<ArrowLeftIcon class="size-3.5" aria-hidden="true" /> Harness
	</a>
	<h1 class="text-lg font-semibold">New instruction or skill</h1>

	<form
		class="flex flex-col gap-3"
		onsubmit={(e) => {
			e.preventDefault();
			write();
		}}
	>
		<fieldset class="grid gap-2 sm:grid-cols-2" disabled={step === 'text'}>
			<legend class="sr-only">Kind</legend>
			{#each ['instruction', 'skill'] as const as k (k)}
				<label
					data-testid="harness-new-kind"
					data-kind={k}
					class={cn(
						'flex cursor-pointer flex-col gap-0.5 rounded-lg border p-2 text-sm',
						kind === k && 'border-primary bg-muted',
						step === 'text' && 'cursor-default opacity-70'
					)}
				>
					<span class="flex items-center gap-2 font-medium">
						<input type="radio" bind:group={kind} value={k} class="accent-primary" />
						{KIND_LABEL[k]}
					</span>
					<span class="text-xs text-muted-foreground">{KIND_HINT[k]}</span>
				</label>
			{/each}
		</fieldset>

		<div class="grid gap-3 sm:grid-cols-2">
			<label
				class="flex flex-col gap-1 text-xs text-muted-foreground"
				data-testid="harness-new-applies"
			>
				Applies
				<SmartSelect
					label="Applies"
					bind:value={at}
					options={places}
					placeholder="Pick a workspace"
					disabled={step === 'text'}
					onchange={moved}
				/>
			</label>
			{#if inWorkspace && !own}
				<label
					class="flex flex-col gap-1 text-xs text-muted-foreground"
					data-testid="harness-new-project"
				>
					In {at}, for
					<SmartSelect
						label="Project"
						value={project}
						options={projectChoices}
						custom={typedProject}
						searchPlaceholder="A project, or a directory's name"
						disabled={step === 'text'}
						onchange={pickProject}
					/>
				</label>
			{/if}
			<label class="flex flex-col gap-1 text-xs text-muted-foreground">
				Name
				<Input
					bind:value={name}
					placeholder={kind === 'skill' ? 'release-checklist' : 'commit-messages'}
					class="font-mono text-foreground"
					disabled={step === 'text'}
					aria-invalid={name !== '' && !nameOk}
					data-testid="harness-new-name"
				/>
			</label>
			{#if own}
				<p class="text-xs text-muted-foreground sm:col-span-2" data-testid="harness-new-paths-kept">
					The text is yours now: which files hold it, if any, is what <code>paths:</code> in its frontmatter
					says. These fields no longer write into it.
				</p>
			{:else if scope}
				<label class="flex flex-col gap-1 text-xs text-muted-foreground sm:col-span-2">
					Only when Claude touches these files (globs, a comma between; empty: always)
					<Input
						bind:value={paths}
						placeholder={inWorkspace ? 'storefront/**, docs/*.md' : 'src/api/**, *.proto'}
						class="font-mono text-foreground"
						disabled={step === 'text'}
						data-testid="harness-new-paths"
					/>
					{#if inWorkspace}
						<span>
							From the root of {at}: a project is its directory, <code>storefront/**</code>.
						</span>
					{:else}
						<span>From wherever a session starts.</span>
					{/if}
				</label>
			{/if}
		</div>
		{#if name && !nameOk}
			<p class="text-xs text-critical" role="alert" data-testid="harness-new-refused">
				A name is lower-case letters, digits, <code>.</code>, <code>_</code> and <code>-</code>, a
				letter or a digit first, at most 64 characters.
			</p>
		{/if}
		{#if scope && nameOk}
			<p class="text-xs text-muted-foreground" data-testid="harness-new-place">
				Its place on a machine is
				<span class="font-mono">{placeOf({ kind, scope, name })}</span>{kind === 'skill'
					? `, where /${name} runs it.`
					: '.'}
				{#if globs.length && !own}
					Claude has it when it touches <span class="font-mono">{globs.join(', ')}</span>.
				{/if}
			</p>
		{/if}
		<div class="flex items-center gap-2">
			{#if step === 'fields'}
				<Button
					type="submit"
					size="sm"
					disabled={!ready}
					needs="harness:write"
					data-testid="harness-new-write"
				>
					{files && dirty ? 'Back to its text' : 'Write its text'}
				</Button>
			{:else}
				<Button type="button" size="sm" variant="outline" onclick={() => (step = 'fields')}>
					Change the fields above
				</Button>
			{/if}
		</div>
	</form>

	{#if files !== null && step === 'text'}
		<!-- NOTE: not a form: the editor's field is one -->
		<div class="flex min-w-0 flex-col gap-3">
			<FilesEditor refused={error || null} bind:files {kind} {name} onsave={create} />
			<label class="flex flex-col gap-1 text-xs text-muted-foreground">
				What it is for, in a line
				<Input
					bind:value={note}
					maxlength={200}
					placeholder="say why, for whoever publishes it"
					class="text-foreground"
					onkeydown={(event: KeyboardEvent) => {
						if (event.key === 'Enter') void create();
					}}
				/>
			</label>
			{#if error}
				<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
					{error}
				</p>
			{/if}
			<div class="flex flex-wrap items-center gap-2">
				<Button
					type="button"
					size="sm"
					disabled={busy}
					needs="harness:write"
					onclick={() => void create()}>Save as a draft</Button
				>
				<Button href="/harness" size="sm" variant="ghost">Cancel</Button>
				<span class="ml-auto text-xs text-muted-foreground">
					Saving makes a draft; publishing it is a step of its own.
				</span>
			</div>
		</div>
	{/if}
</div>
