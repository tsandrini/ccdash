<script lang="ts">
	// Imports what lies on the machines' disks into the hub: one copy or
	// several, each listed with the entry it becomes (a new one under a
	// name, or a draft of the one it belongs to). The drafts wait as any
	// draft does, unless the import is told to publish them as they are,
	// which takes `harness:publish` and is said in the button. Nothing on
	// a machine changes. What came of each is shown in its row.
	import { untrack } from 'svelte';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { importHarnessFound } from '#lib/api/index.js';
	import type {
		HarnessEntry,
		HarnessFound,
		HarnessFoundCopy,
		HarnessImportResult
	} from '#lib/api/types.js';
	import SheetDialog from '#lib/components/app/SheetDialog.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { plural } from '#lib/format.js';
	import { globsOf, refusalText } from '#lib/harness.js';
	import {
		FOUND_KIND_LABEL,
		entryOf,
		foundPath,
		importItem,
		pathable,
		pathsNote,
		pickOf,
		pickProblem,
		replaces,
		resultText,
		type Picked
	} from '#lib/harness-found.js';
	import { live } from '#lib/live/store.svelte.js';
	import { privacy } from '#lib/private.svelte.js';
	import { cn } from '#lib/utils.js';

	let {
		picks,
		entries = null,
		found = null,
		onclose,
		ondone
	}: {
		/** The copies to import; null while the dialog is closed. */
		picks: { item: HarnessFound; copy: HarnessFoundCopy }[] | null;
		/** The hub's entries, where the page has them: the names that are
		 * taken, and what a copy's entry has as its paths and its published
		 * version. Null: the form proposes without them and the hub decides. */
		entries?: HarnessEntry[] | null;
		/** What lies on disk, where the page has it: the names that are other
		 * files' by where they lie. Null: the hub decides. */
		found?: HarnessFound[] | null;
		/** The dialog was closed. */
		onclose: () => void;
		/** The hub answered: the lists are read again. */
		ondone?: (results: HarnessImportResult[]) => void | Promise<void>;
	} = $props();

	/** The picks as the form holds them; kept while the dialog closes. */
	let picked = $state<Picked[]>([]);
	/** The files of projects are imported with the others. */
	let withProjects = $state(false);
	const ofProjects = $derived(picked.filter((pick) => pick.item.project !== null));
	/** Files of projects are among others: left out unless asked for. */
	const mixed = $derived(ofProjects.length > 0 && ofProjects.length < picked.length);
	const form = $derived(
		mixed && !withProjects ? picked.filter((pick) => pick.item.project === null) : picked
	);
	let publish = $state(false);
	let note = $state('');
	let busy = $state(false);
	let error = $state('');
	/** What the hub answered, by the copy's id; null until it was asked. */
	let results = $state<Map<number, HarnessImportResult> | null>(null);

	const shown = $derived(picks !== null);
	$effect(() => {
		if (!shown) return;
		// NOTE: on opening only. The copies are read again while it is open (the
		// hub's answer, a change elsewhere), and neither a form half filled nor
		// what came of an import is to go with that
		untrack(() => {
			picked = (picks ?? []).map(({ item, copy }) => pickOf(item, copy, entries, found));
			withProjects = false;
			publish = false;
			note = '';
			busy = false;
			error = '';
			results = null;
		});
	});

	const mayPublish = $derived(access.can('harness:publish'));
	const problems = $derived(
		form.map((pick, at) => pickProblem(pick, form.slice(0, at), entries, found))
	);
	const problem = $derived(problems.find((one) => one !== undefined));
	/** How many of the picks replace a published version when published. */
	const replaced = $derived(form.filter((pick) => replaces(pick.copy, entries)).length);
	const made = $derived([...(results?.values() ?? [])].filter((one) => one.entry !== undefined));
	/** The one entry to go to after an import of one copy. */
	const opened = $derived(form.length === 1 ? made[0] : undefined);

	async function send() {
		if (busy || problem || results || !form.length) return;
		busy = true;
		error = '';
		try {
			const answer = await importHarnessFound({
				items: form.map((pick) => importItem(pick, globsOf(pick.paths))),
				publish,
				...(note.trim() ? { note: note.trim() } : {})
			});
			results = new Map(answer.results.map((one) => [one.found, one]));
			await ondone?.(answer.results);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = refusalText(e);
		} finally {
			busy = false;
		}
	}
</script>

<SheetDialog
	title={form.length === 1 ? 'Import it into the hub' : `Import ${form.length} into the hub`}
	data-testid="found-import-dialog"
	class="sm:max-w-2xl"
	bind:open={
		() => shown,
		(open) => {
			if (!open) onclose();
		}
	}
>
	{#snippet description()}
		The hub takes each text as it lies on its machine and keeps it as a version of an entry. The
		files on the machines stay as they are.
	{/snippet}

	<form
		id="found-import-form"
		class="flex flex-col gap-4"
		onsubmit={(e) => {
			e.preventDefault();
			void send();
		}}
	>
		{#if ofProjects.length && !results}
			<div class="rounded-md border border-warning/60 bg-warning/10 p-2 text-xs">
				<p data-testid="found-import-projects">
					{plural(ofProjects.length, 'file')}
					{ofProjects.length === 1 ? 'lies' : 'lie'} in a project ({[
						...new Set(ofProjects.map((pick) => pick.item.project))
					].join(', ')}). A project keeps its own: with a copy in the hub Claude reads the text
					twice, and the copy does not follow what changes there.
				</p>
				{#if mixed}
					<label class="mt-1.5 flex w-fit cursor-pointer items-center gap-2 font-medium">
						<input
							type="checkbox"
							class="accent-primary"
							bind:checked={withProjects}
							disabled={busy}
							data-testid="found-import-with-projects"
						/>
						Import {ofProjects.length === 1 ? 'it' : 'them'} all the same
					</label>
				{/if}
			</div>
		{/if}
		<ul class="flex flex-col divide-y divide-border/60">
			{#each form as pick, at (pick.copy.id)}
				{@const result = results?.get(pick.copy.id)}
				{@const said = result ? resultText(result, pick.name) : null}
				{@const standing = pick.copy.standing}
				<li class="flex flex-col gap-1.5 py-2.5 first:pt-0" data-testid="found-import-item">
					<span class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
						<span class="font-mono text-sm break-all">{foundPath(pick.item)}</span>
						<span class="text-xs text-muted-foreground"
							>{FOUND_KIND_LABEL[pick.item.kind].toLowerCase()} · on {pick.copy.machines.join(
								', '
							)}</span
						>
					</span>
					{#if said}
						<p
							class={cn('text-xs', said.ok ? 'text-good' : 'text-critical')}
							role={said.ok ? undefined : 'alert'}
							data-testid="found-import-result"
						>
							{said.text}
							{#if result?.entry !== undefined}
								<a
									href="/harness/{result.entry}{result.published ? '' : '?tab=drafts'}"
									class="underline underline-offset-2">Open it</a
								>
							{/if}
						</p>
					{:else}
						{@const paths = pathable(pick.item, pick.copy)}
						{#if standing.is !== 'absent'}
							<p class="text-xs text-muted-foreground" data-testid="found-import-becomes">
								Becomes a draft of <span class="font-mono">{standing.name}</span>, which it differs
								from (version {standing.version}).
								{#if entryOf(pick.copy, entries)?.published === null}
									<!-- NOTE: an import binds a file to its entry, a rejected one too -->
									<a href="/harness/{standing.entry}" class="underline underline-offset-2"
										>{standing.name}</a
									>
									was never published: remove it to keep this file under another name.
								{/if}
							</p>
						{/if}
						{#if standing.is === 'absent' || paths}
							<div class="grid gap-2 sm:grid-cols-2">
								{#if standing.is === 'absent'}
									<label class="flex flex-col gap-1 text-xs text-muted-foreground">
										Kept in the hub as
										<Input
											bind:value={pick.name}
											class="font-mono"
											autocapitalize="off"
											autocomplete="off"
											spellcheck={false}
											disabled={busy}
											aria-invalid={problems[at] !== undefined}
											data-testid="found-import-name"
										/>
									</label>
								{/if}
								{#if paths}
									<label class="flex flex-col gap-1 text-xs text-muted-foreground">
										Claude has it when it touches
										<Input
											bind:value={pick.paths}
											class="font-mono"
											autocapitalize="off"
											autocomplete="off"
											spellcheck={false}
											disabled={busy}
											placeholder="always, in all of {live.wsName(pick.item.workspace ?? '')}"
											data-testid="found-import-paths"
										/>
									</label>
								{/if}
							</div>
						{/if}
						{#if paths}
							<p class="text-xs text-muted-foreground">
								In the hub an entry is its workspace's, and its paths say which project it is for:
								they are put before the text as a frontmatter. Globs, a comma between; none: all of
								{live.wsName(pick.item.workspace ?? '')}.
							</p>
						{/if}
						{#if problems[at]}
							<p class="text-xs text-critical" role="alert" data-testid="found-import-problem">
								{problems[at]}
							</p>
						{/if}
						{#if pick.item.kind === 'file' && pick.item.project === null && standing.is === 'absent'}
							<p class="text-xs text-warning" data-testid="found-import-twice">
								Once published it is written beside this one, as
								<span class="font-mono">rules/{pick.name || '<name>'}.md</span>: Claude reads the
								text twice until you delete the <span class="font-mono">CLAUDE.md</span>.
							</p>
						{/if}
						{#if pathsNote(pick.item, pick.copy)}
							<p class="text-xs text-muted-foreground" data-testid="found-import-paths-note">
								{pathsNote(pick.item, pick.copy)}
							</p>
						{/if}
						{#if pick.item.workspace !== null && privacy.isPrivate(pick.item.workspace, pick.item.project)}
							<p class="text-xs text-warning" data-testid="found-import-private">
								{pick.item.project} is a private project, and an entry is its workspace's: whoever reads
								{live.wsName(pick.item.workspace ?? '')}'s entries reads this text and its name,
								with or without the project.
							</p>
						{/if}
					{/if}
				</li>
			{/each}
		</ul>

		{#if !results}
			<div class="grid gap-2 sm:grid-cols-2">
				<label
					class={cn(
						'flex cursor-pointer flex-col gap-0.5 rounded-lg border p-2 text-sm',
						!publish && 'border-primary bg-muted'
					)}
					data-testid="found-import-as-drafts"
				>
					<span class="flex items-center gap-2 font-medium">
						<input
							type="radio"
							name="found-import-how"
							bind:group={publish}
							value={false}
							class="accent-primary"
							disabled={busy}
						/>
						As {form.length === 1 ? 'a draft' : 'drafts'}
					</span>
					<span class="text-xs text-muted-foreground"
						>{form.length === 1 ? 'It waits' : 'Each waits'} in the Harness area until it is published
						or rejected.</span
					>
				</label>
				<label
					class={cn(
						'flex flex-col gap-0.5 rounded-lg border p-2 text-sm',
						mayPublish ? 'cursor-pointer' : 'opacity-60',
						publish && 'border-primary bg-muted'
					)}
					title={access.why('harness:publish')}
					data-testid="found-import-publish"
				>
					<span class="flex items-center gap-2 font-medium">
						<input
							type="radio"
							name="found-import-how"
							bind:group={publish}
							value={true}
							class="accent-primary"
							disabled={busy || !mayPublish}
						/>
						Published, as {form.length === 1 ? 'it is' : 'they are'} on disk
					</span>
					<span class="text-xs text-muted-foreground">
						{#if !mayPublish}
							{access.why('harness:publish') ?? 'Publishing takes harness:publish.'}
						{:else}
							The hub's published {form.length === 1 ? 'version says' : 'versions say'} what Claude reads
							today{replaced
								? `; ${replaced === form.length ? (replaced === 1 ? 'it replaces' : 'they replace') : `${replaced} of them replace`} what is published now`
								: ''}.
						{/if}
					</span>
				</label>
			</div>
			<label class="flex flex-col gap-1 text-xs text-muted-foreground">
				Note, for the history
				<Input
					bind:value={note}
					maxlength={200}
					disabled={busy}
					placeholder={form[0]
						? `imported from ${form[0].copy.machines.join(', ')}: ${form[0].item.path}`
						: ''}
					data-testid="found-import-note"
				/>
			</label>
		{/if}
	</form>

	{#snippet notice()}
		{#if error}
			<p class="py-2 text-sm text-destructive" role="alert" data-testid="found-import-refused">
				{error}
			</p>
		{:else if results && form.length > 1}
			<p class="py-2 text-xs text-muted-foreground" data-testid="found-import-done">
				{made.length} of {plural(form.length, 'file')} imported{made.length < form.length
					? ': the others are as they were'
					: ''}.
			</p>
		{/if}
	{/snippet}

	{#snippet footer()}
		{#if results}
			{#if opened?.entry !== undefined}
				<Button
					variant="outline"
					href="/harness/{opened.entry}{opened.published ? '' : '?tab=drafts'}"
					data-testid="found-import-open"
				>
					Open {opened.published ? 'the entry' : 'the draft'}
				</Button>
			{/if}
			<Button onclick={onclose} data-testid="found-import-close">Done</Button>
		{:else}
			<Button variant="outline" onclick={onclose}>Cancel</Button>
			<Button
				type="submit"
				form="found-import-form"
				disabled={busy || problem !== undefined || !form.length}
				needs={publish ? 'harness:publish' : 'harness:write'}
				data-testid="found-import-send"
			>
				{publish
					? `Import and publish ${form.length === 1 ? 'it' : form.length}`
					: form.length === 1
						? 'Import as a draft'
						: `Import ${form.length} as drafts`}
			</Button>
		{/if}
	{/snippet}
</SheetDialog>
