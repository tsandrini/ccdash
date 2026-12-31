<script lang="ts">
	// One instruction or skill: its text (the published version, or the one
	// the address names), the drafts that wait with their difference from
	// what is published and the buttons that decide them, and its history.
	// A change made here is a draft; publishing is a step of its own, with
	// what it replaces said first. `?tab=` and `?version=` are the address's.
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import { untrack } from 'svelte';
	import { beforeNavigate, goto } from '$app/navigation';
	import { page } from '$app/state';
	import { access } from '#lib/access.svelte.js';
	import type { HarnessFile, HarnessOn, HarnessVersion, HarnessView } from '#lib/api/types.js';
	import { ApiError, Unauthorized } from '#lib/api/client.js';
	import {
		draftHarness,
		fetchHarnessEntry,
		fetchHarnessMachines,
		publishHarness,
		rejectHarness,
		removeHarness,
		restoreHarness,
		withdrawHarness
	} from '#lib/api/index.js';
	import DraftCard from '#lib/components/harness/DraftCard.svelte';
	import FilesEditor from '#lib/components/harness/FilesEditor.svelte';
	import FilesView from '#lib/components/harness/FilesView.svelte';
	import Machines from '#lib/components/harness/Machines.svelte';
	import StateBadge from '#lib/components/harness/StateBadge.svelte';
	import VersionDiff from '#lib/components/harness/VersionDiff.svelte';
	import VersionsTable from '#lib/components/harness/VersionsTable.svelte';
	import Warnings from '#lib/components/harness/Warnings.svelte';
	import Who from '#lib/components/harness/Who.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect, type Choice } from '#lib/components/ui/smart-select/index.js';
	import { fmtDuration, fmtStamp, plural } from '#lib/format.js';
	import {
		KIND_HINT,
		KIND_LABEL,
		STATE_LABEL,
		UNREAD_WHY,
		appliesOf,
		baseOf,
		eventText,
		mainFile,
		placeOf,
		projectFor,
		publishPlan,
		type PublishPlan,
		refusalText,
		sameFiles,
		standing,
		whenText,
		type Loaded
	} from '#lib/harness.js';
	import { publishReach } from '#lib/harness-machines.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';
	import InBar from '#lib/components/shell/InBar.svelte';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import Views from '#lib/components/shell/Views.svelte';
	import type { MenuItem } from '#lib/menu.js';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import { shell } from '#lib/shell.svelte.js';

	const id = $derived(Number(page.params.id));
	const tab = $derived(page.url.searchParams.get('tab') ?? 'text');
	const asked = $derived.by(() => {
		const n = Number(page.url.searchParams.get('version'));
		return Number.isInteger(n) && n > 0 ? n : null;
	});

	let view = $state.raw<HarnessView | null>(null);
	/** How the entries stand on the machines, and this one. */
	let allOn = $state.raw<HarnessOn[]>([]);
	const machines = $derived(allOn.filter((on) => on.entry === id));
	/** The files and warnings of the versions read so far: a version never changes. */
	let loaded = $state<Record<number, Loaded>>({});
	let error = $state('');
	let missing = $state(false);
	/** Versions asked for and not yet answered. */
	const pending: Record<number, true> = {};

	const entry = $derived(view?.entry ?? null);
	const published = $derived(entry?.published?.version ?? null);
	const stands = $derived(entry ? standing(entry) : null);
	/** Whether the address names a version this entry does not have. */
	const unknown = $derived(
		asked !== null && !!view && !view.versions.some((v) => v.version === asked)
	);
	/** The version the text tab shows. */
	const shown = $derived(
		(unknown ? null : asked) ??
			published ??
			entry?.drafts[0]?.version ??
			view?.versions[0]?.version ??
			null
	);
	const shownMeta = $derived(view?.versions.find((v) => v.version === shown) ?? null);
	const main = $derived(entry ? mainFile(entry.kind, entry.name) : '');
	/** The project a workspace's entry is for, by the paths of its frontmatter. */
	const project = $derived(entry ? projectFor(entry) : null);
	const versionChoices = $derived<Choice[]>(
		(view?.versions ?? []).map((v) => ({
			value: String(v.version),
			label: `version ${v.version}`,
			hint: v.note || undefined,
			meta: STATE_LABEL[v.state]
		}))
	);
	const ago = (at: number) => `${fmtDuration(Math.max(0, live.now - at))} ago`;

	async function load(version: number | null) {
		const of = id;
		try {
			const got = await fetchHarnessEntry(of, version);
			// NOTE: an answer that comes after the page went on to another entry is not this entry's
			if (of !== id) return;
			view = got;
			loaded[got.shown] = { files: got.files, warnings: got.warnings };
			error = '';
			missing = false;
		} catch (e) {
			if (of !== id) return;
			if (e instanceof Unauthorized) live.needToken = true;
			else if (e instanceof ApiError && e.status === 404 && !view) missing = true;
			else error = (e as Error).message;
		}
	}

	/** Reads how the entries stand on the machines; without it the page is
	 * as it was. */
	async function loadMachines() {
		try {
			allOn = (await fetchHarnessMachines()).machines;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}

	/** Reads a version's files unless they are here or on their way. */
	function need(version: number | null) {
		if (version === null || loaded[version] || pending[version]) return;
		pending[version] = true;
		void load(version).finally(() => delete pending[version]);
	}

	$effect(() => {
		void id;
		untrack(() => {
			view = null;
			loaded = {};
			for (const version of Object.keys(pending)) delete pending[Number(version)];
			editing = null;
			confirming = null;
			removing = false;
			compareA = undefined;
			compareB = null;
			error = '';
			actionError = '';
			notice = '';
		});
	});

	$effect(() => {
		void id;
		void live.harness;
		if (live.ready && access.can('harness:read'))
			untrack(() => {
				void load(null);
				void loadMachines();
			});
	});

	/** The version the history compares (null: the one shown), and what it
	 * is compared with: a version, nothing (null), or by default (undefined)
	 * the version it was made from. */
	let compareB = $state<number | null>(null);
	let compareA = $state<number | null | undefined>(undefined);
	const pairB = $derived(compareB ?? shown);
	const pairA = $derived(
		compareA !== undefined
			? compareA
			: (view?.versions.find((v) => v.version === pairB)?.base ?? null)
	);

	$effect(() => {
		if (!view) return;
		const wanted =
			tab === 'drafts'
				? [published, ...(entry?.drafts.map((d) => d.version) ?? [])]
				: tab === 'history'
					? [pairA, pairB]
					: [shown];
		untrack(() => wanted.forEach(need));
	});

	function setTab(value: string, version: number | null = asked) {
		const url = new URL(page.url.href);
		if (value === 'text') url.searchParams.delete('tab');
		else url.searchParams.set('tab', value);
		if (version === null) url.searchParams.delete('version');
		else url.searchParams.set('version', String(version));
		// NOTE: through the router: `page.url` does not follow the browser's own `history.replaceState`
		return goto(url, { replace: true, reset: false });
	}

	let busy = $state(false);
	let actionError = $state('');
	let notice = $state('');

	/** Runs a write; its error is said where the buttons are. */
	async function run<T>(action: () => Promise<T>): Promise<T | null> {
		busy = true;
		actionError = '';
		try {
			return await action();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else actionError = (e as Error).message;
			return null;
		} finally {
			busy = false;
			void load(null);
		}
	}

	// Editing: a copy of a version's files, saved as a draft.
	type Editing = {
		files: HarnessFile[];
		note: string;
		/** The version whose text this started as. */
		from: number | null;
		/** The version the draft will name as made from (`baseOf`), fixed when
		 * the editing starts: what is published since then makes it a draft
		 * that is behind, which is what it is. */
		base: number | null;
	};
	let editing = $state<Editing | null>(null);
	let saveError = $state('');
	const dirty = $derived(
		!!editing &&
			!sameFiles(editing.files, editing.from !== null ? (loaded[editing.from]?.files ?? []) : [])
	);

	function startEdit(from: number | null) {
		const files = from !== null ? loaded[from]?.files : [];
		if (!files) return;
		if (dirty && !confirm('Drop what you wrote and start from this version?')) return;
		const base = baseOf(view?.versions.find((v) => v.version === from));
		editing = { files: files.map((file) => ({ ...file })), note: '', from, base };
		saveError = '';
		notice = '';
		void setTab('text', from === published ? null : from);
	}

	async function save() {
		// NOTE: also reached by Ctrl Enter and `:w`, which no button's state holds back
		if (!editing || !entry || busy || !dirty || !access.can('harness:write')) return;
		busy = true;
		saveError = '';
		try {
			const written = await draftHarness(entry.id, {
				base: editing.base,
				files: editing.files.map(({ path, content, encoding, executable }) => ({
					path,
					content,
					encoding,
					executable
				})),
				note: editing.note
			});
			// NOTE: a text the hub merged is not the one that was typed: it is read like any other
			const { version, merged } = written.version;
			if (merged === null) loaded[version] = { files: editing.files, warnings: written.warnings };
			editing = null;
			notice = merged
				? `Saved as version ${version}, a draft, merged with version ${merged} that was published meanwhile: read it before you publish it.`
				: `Saved as version ${version}, a draft: it waits here until it is published.`;
			await load(null);
			await setTab('drafts', written.version.version);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else saveError = refusalText(e);
		} finally {
			busy = false;
		}
	}

	/** The draft the address names, brought into sight once it is there. */
	let scrolled = '';
	$effect(() => {
		const key = `${id}/${asked}`;
		if (tab !== 'drafts' || asked === null || !view || scrolled === key) return;
		const card = document.getElementById(`draft-${asked}`);
		if (!card) return;
		scrolled = key;
		card.scrollIntoView({ block: 'nearest' });
	});

	beforeNavigate((navigation) => {
		if (!dirty || navigation.to?.url.pathname === page.url.pathname) return;
		// NOTE: on a reload or a closed tab the browser asks itself, and blocks a `confirm`
		if (navigation.willUnload) return navigation.cancel();
		if (!confirm('The draft you are writing is not saved. Leave it?')) navigation.cancel();
	});

	// Deciding.
	/**
	 * The draft the publish dialog asks about, with what it said when it
	 * opened. NOTE: kept as said: an entry that changes under an open dialog
	 * must not change what its button sends; the hub refuses what came too
	 * late, and only then is the plan made anew.
	 */
	let confirming = $state.raw<{ draft: HarnessVersion; plan: PublishPlan } | null>(null);
	let removing = $state(false);

	function ask(draft: HarnessVersion) {
		if (!entry) return;
		actionError = '';
		confirming = { draft, plan: publishPlan(draft, entry) };
	}
	const mine = (draft: HarnessVersion) =>
		draft.origin.kind === 'panel' && (draft.origin.token ?? null) === (access.me?.id ?? null);

	async function publish() {
		if (!confirming || !entry) return;
		const { draft, plan } = confirming;
		const done = await run(() => publishHarness(entry.id, draft.version, plan.body));
		if (done) {
			confirming = null;
			notice = `Version ${draft.version} is published.`;
			await setTab('text', null);
			return;
		}
		// refused: the hub's sentence stays, over what publishing would ask of the entry as it is now
		await load(null);
		const waits = view?.entry.drafts.find((v) => v.version === draft.version);
		confirming = waits && view ? { draft: waits, plan: publishPlan(waits, view.entry) } : null;
	}

	async function reject(draft: HarnessVersion) {
		if (!entry) return;
		if (await run(() => rejectHarness(entry.id, draft.version)))
			notice =
				draft.origin.kind === 'machine'
					? `Version ${draft.version} is rejected. It stays in the history, and ${draft.origin.detail ?? 'the machine'} gets the published text back.`
					: `Version ${draft.version} is rejected. It stays in the history.`;
	}

	async function withdraw(draft: HarnessVersion) {
		if (!entry) return;
		if (await run(() => withdrawHarness(entry.id, draft.version)))
			notice = `Version ${draft.version} is withdrawn. It stays in the history.`;
	}

	async function restore(version: number) {
		if (!entry) return;
		const written = await run(() => restoreHarness(entry.id, version));
		if (!written) return;
		notice = `Version ${version} is a draft again, as version ${written.version.version}.`;
		await setTab('drafts', written.version.version);
	}

	async function remove() {
		if (!entry) return;
		// NOTE: no notice: the page says of a removed entry who removed it and when
		if (await run(() => removeHarness(entry.id))) notice = '';
		removing = false;
	}

	const actions = (): MenuItem[][] =>
		stands === 'removed'
			? []
			: [
					[
						{
							id: 'remove',
							label: 'Remove…',
							about: 'From every machine; its history stays',
							icon: Trash2Icon,
							destructive: true,
							why: access.why('harness:publish'),
							run: () => (removing = true)
						}
					]
				];
</script>

<svelte:head>
	<title>{entry?.name ?? 'Harness'} · ccdash</title>
</svelte:head>

<div class="mx-auto flex max-w-5xl min-w-0 flex-col gap-3 p-3 sm:p-4">
	{#if missing}
		<PageHead title="Not here" crumbs={[{ label: 'Harness', href: '/harness' }]} scoped={false} />
		<p class="text-sm text-muted-foreground">
			There is no such instruction or skill, or this key does not see it.
		</p>
	{:else if !view || !entry}
		<PageHead title="An entry" crumbs={[{ label: 'Harness', href: '/harness' }]} scoped={false} />
		<p class="text-sm text-muted-foreground">{error || 'Loading…'}</p>
	{:else}
		{#snippet mark()}
			<span class="rounded-full border px-2 py-0.5 text-xs" title={KIND_HINT[entry.kind]}
				>{KIND_LABEL[entry.kind]}</span
			>
			{#if entry.scope.at === 'everywhere'}
				<span class="rounded-full border px-2 py-0.5 text-xs">Everywhere</span>
			{:else}
				<a
					href="{projectHref(entry.scope.workspace, project)}?tab=harness"
					class="rounded-full border px-2 py-0.5 text-xs hover:bg-muted"
					title="The instructions and skills of {project ?? live.wsName(entry.scope.workspace)}"
					data-testid="harness-for"
					>{project
						? `${live.wsName(entry.scope.workspace)} › ${project}`
						: `Workspace ${live.wsName(entry.scope.workspace)}`}</a
				>
			{/if}
			{#if stands !== 'published'}
				<StateBadge state={stands ?? 'unpublished'} />
			{/if}
		{/snippet}
		<PageHead
			title={entry.name}
			crumbs={[{ label: 'Harness', href: '/harness' }]}
			{mark}
			{actions}
			scoped={false}
		/>
		{#if !editing}
			<InBar place="main">
				<Button
					size="sm"
					variant="outline"
					class={shell.phone ? 'self-end' : 'h-8'}
					needs="harness:write"
					disabled={shown !== null && !loaded[shown]}
					data-testid="harness-edit"
					onclick={() => startEdit(shown)}
				>
					<PencilIcon class="size-3.5" aria-hidden="true" /> Edit
				</Button>
			</InBar>
		{/if}
		<p class="text-xs text-muted-foreground">
			<span class="font-mono">{placeOf(entry)}</span>
			·
			{#if appliesOf(entry).when === 'unread'}
				<span title={UNREAD_WHY}>when Claude has it is not known</span>
			{:else}
				Claude has it {whenText(appliesOf(entry))}
			{/if}
			{#if entry.published && stands === 'published'}
				· version {entry.published.version} published
				{entry.published.decided_at ? ago(entry.published.decided_at) : ''} by
				<Who origin={entry.published.decided_by} />
			{/if}
		</p>

		<Machines {entry} {machines} />

		{#if stands === 'removed'}
			<div
				class="flex flex-wrap items-center gap-2 rounded-md border border-critical/50 bg-critical/5 p-2 text-sm"
				data-testid="harness-removed"
			>
				<span class="min-w-0 flex-1">
					Removed {entry.removed_at ? ago(entry.removed_at) : ''} by <Who
						origin={entry.removed_by}
					/>. Its history stays; publishing a draft of it brings it back.
				</span>
				{#if published !== null && !entry.drafts.length}
					<Button
						size="sm"
						variant="outline"
						needs="harness:write"
						disabled={busy}
						onclick={() => restore(published)}>Draft version {published} again</Button
					>
				{/if}
			</div>
		{/if}

		{#if notice}
			<p
				class="rounded-md border border-working/50 bg-working/5 p-2 text-sm"
				role="status"
				data-testid="harness-notice"
			>
				{notice}
			</p>
		{/if}
		{#if error || actionError}
			<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
				{actionError || error}
			</p>
		{/if}

		<InBar place="views">
			<Views
				label="Its text, drafts and history"
				views={[
					{ id: 'text', label: editing ? 'Editing' : 'Text' },
					{ id: 'drafts', label: 'Drafts', wants: entry.drafts.length },
					{ id: 'history', label: 'History' }
				]}
				now={tab}
				onpick={setTab}
			/>
		</InBar>

		{#if tab === 'drafts'}
			<section class="flex flex-col gap-3">
				{#if !entry.drafts.length}
					<p class="text-sm text-muted-foreground">No draft waits. Edit makes one.</p>
				{/if}
				{#each entry.drafts as draft (draft.version)}
					<DraftCard
						{entry}
						{draft}
						own={loaded[draft.version]}
						against={published === null ? null : loaded[published]}
						behind={view.behind.find((one) => one.version === draft.version)}
						mine={mine(draft)}
						marked={asked === draft.version && entry.drafts.length > 1}
						{busy}
						onpublish={() => ask(draft)}
						onreject={() => reject(draft)}
						onwithdraw={() => withdraw(draft)}
						onedit={() => startEdit(draft.version)}
					/>
				{/each}
			</section>
		{:else if tab === 'history'}
			<section class="flex flex-col gap-4">
				<VersionsTable
					entry={entry.id}
					versions={view.versions}
					{busy}
					oncompare={(version) => {
						compareB = version;
						compareA = undefined;
					}}
					onrestore={restore}
				/>

				{#if pairB !== null}
					<div class="flex flex-col gap-2">
						<h2 class="flex flex-wrap items-center gap-2 text-sm font-semibold">
							What version
							<span class="w-40 font-normal" data-testid="harness-compare-version">
								<SmartSelect
									label="The newer version"
									value={String(pairB)}
									options={versionChoices}
									class="h-7"
									onchange={(picked) => {
										compareB = Number(picked);
										compareA = undefined;
									}}
								/>
							</span>
							changed against
							<span class="w-40 font-normal" data-testid="harness-compare-with">
								<SmartSelect
									label="The version to compare with"
									value={String(pairA ?? 0)}
									options={[
										{ value: '0', label: 'nothing', hint: 'the whole of it as new' },
										...versionChoices
									]}
									class="h-7"
									onchange={(picked) => (compareA = Number(picked) || null)}
								/>
							</span>
						</h2>
						{#if loaded[pairB] && (pairA === null || loaded[pairA])}
							<VersionDiff
								before={pairA === null ? [] : loaded[pairA].files}
								after={loaded[pairB].files}
								from={pairA === null ? 'nothing' : `version ${pairA}`}
							/>
						{:else}
							<p class="text-sm text-muted-foreground">Reading the two versions…</p>
						{/if}
					</div>
				{/if}

				<div class="flex flex-col gap-1">
					<h2 class="text-sm font-semibold">What happened</h2>
					<ol class="flex flex-col text-sm">
						{#each view.log as event, index (index)}
							<li class="flex flex-wrap items-baseline gap-x-2 border-b py-1 last:border-b-0">
								<span class="min-w-0 flex-1">{eventText(event)}</span>
								<span
									class="text-xs whitespace-nowrap text-muted-foreground"
									title={fmtStamp(event.at)}
								>
									<Who origin={event.by} /> · {ago(event.at)}
								</span>
							</li>
						{/each}
					</ol>
				</div>
			</section>
		{:else if editing}
			<!-- NOTE: not a form: the editor's field is one -->
			<div class="flex min-w-0 flex-col gap-3">
				<p class="text-xs text-muted-foreground" data-testid="harness-edit-hint">
					{#if editing.from !== null}
						Starting from version {editing.from}{editing.from === published
							? ', the published one'
							: editing.base !== null && editing.base !== editing.from
								? `, which was made from version ${editing.base}`
								: ''}.
					{/if}
					Saving makes a draft; publishing it is a step of its own.
					{#if editing.base !== published && published !== null}
						Version {published} is the published one: the draft will be behind it, and say so.
					{/if}
				</p>
				<FilesEditor
					refused={saveError || null}
					bind:files={editing.files}
					kind={entry.kind}
					name={entry.name}
					onsave={save}
				/>
				<label class="flex flex-col gap-1 text-xs text-muted-foreground">
					What it changes, in a line
					<Input
						bind:value={editing.note}
						maxlength={200}
						placeholder="say why, for whoever publishes it"
						class="text-foreground"
						onkeydown={(event: KeyboardEvent) => {
							if (event.key === 'Enter') void save();
						}}
					/>
				</label>
				{#if saveError}
					<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
						{saveError}
					</p>
				{/if}
				<div class="flex flex-wrap items-center gap-2">
					<Button
						type="button"
						size="sm"
						disabled={busy || !dirty}
						needs="harness:write"
						data-testid="harness-save"
						onclick={() => void save()}
					>
						Save as a draft
					</Button>
					<Button
						type="button"
						size="sm"
						variant="ghost"
						onclick={() => {
							if (!dirty || confirm('Drop what you wrote?')) editing = null;
						}}>Cancel</Button
					>
					<span class="ml-auto text-xs text-muted-foreground">
						{dirty ? 'Ctrl Enter saves' : 'Nothing changed yet'}
					</span>
				</div>
			</div>
		{:else}
			<section class="flex min-w-0 flex-col gap-2">
				{#if unknown}
					<p
						class="rounded-md border bg-muted/40 p-2 text-sm"
						role="status"
						data-testid="harness-no-version"
					>
						There is no version {asked} of this entry. This is
						{shown === published ? 'the published one' : `version ${shown}`}.
					</p>
				{/if}
				{#if shownMeta && shown !== published}
					<div class="flex flex-wrap items-center gap-2 rounded-md border bg-muted/40 p-2 text-sm">
						<span class="min-w-0 flex-1">
							This is version {shownMeta.version}
							<StateBadge state={shownMeta.state} class="mx-1" />
							{shownMeta.note ? `“${shownMeta.note}”` : ''}
							<span class="text-xs text-muted-foreground"
								>· <Who origin={shownMeta.origin} /> · {ago(shownMeta.created_at)}</span
							>
						</span>
						{#if shownMeta.state === 'draft'}
							<Button
								size="xs"
								variant="outline"
								onclick={() => setTab('drafts', shownMeta.version)}>Decide on it</Button
							>
						{/if}
						{#if published !== null}
							<Button size="xs" variant="ghost" onclick={() => setTab('text', null)}
								>The published one</Button
							>
						{/if}
					</div>
				{/if}
				{#if shown === null}
					<p class="text-sm text-muted-foreground">This entry has no version.</p>
				{:else if !loaded[shown]}
					<p class="text-sm text-muted-foreground">Reading version {shown}…</p>
				{:else}
					<Warnings warnings={loaded[shown].warnings} />
					<FilesView files={loaded[shown].files} {main} />
					{#if shownMeta}
						<p class="text-xs text-muted-foreground">
							{plural(shownMeta.lines, 'line')} in {main}{shownMeta.files > 1
								? `, ${shownMeta.files} files`
								: ''}
						</p>
					{/if}
				{/if}
			</section>
		{/if}
	{/if}
</div>

<Dialog.Root
	open={confirming !== null}
	onOpenChange={(open) => {
		if (!open) confirming = null;
	}}
>
	<Dialog.Content data-testid="harness-publish-dialog">
		{#if confirming && entry}
			{@const plan = confirming.plan}
			<Dialog.Header>
				<Dialog.Title>Publish version {confirming.draft.version} of “{entry.name}”?</Dialog.Title>
				<Dialog.Description>
					{#each plan.says as line (line)}
						<span class="block">{line}</span>
					{/each}
					<span class="block" data-testid="harness-publish-reach"
						>{publishReach(machines, entry)}</span
					>
				</Dialog.Description>
			</Dialog.Header>
			<Warnings warnings={loaded[confirming.draft.version]?.warnings ?? []} />
			{#if actionError}
				<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
					{actionError}
				</p>
			{/if}
			<Dialog.Footer>
				<Button variant="ghost" onclick={() => (confirming = null)}>Cancel</Button>
				<Button
					variant={plan.care ? 'destructive' : 'default'}
					disabled={busy}
					needs="harness:publish"
					data-testid="harness-publish-confirm"
					onclick={publish}
				>
					{plan.label}
				</Button>
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={removing}>
	<Dialog.Content data-testid="harness-remove-dialog">
		{#if entry}
			<Dialog.Header>
				<Dialog.Title>Remove “{entry.name}”?</Dialog.Title>
				<Dialog.Description>
					Its files are taken off the machines, but for a copy that was changed there, which stays.
					Its versions and its history stay here, and publishing a draft of it brings it back.
				</Dialog.Description>
			</Dialog.Header>
			<Dialog.Footer>
				<Button variant="ghost" onclick={() => (removing = false)}>Cancel</Button>
				<Button
					variant="destructive"
					disabled={busy}
					needs="harness:publish"
					data-testid="harness-remove-confirm"
					onclick={remove}>Remove</Button
				>
			</Dialog.Footer>
		{/if}
	</Dialog.Content>
</Dialog.Root>
