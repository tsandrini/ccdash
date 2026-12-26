<script lang="ts">
	// One copy of what a machine found on disk: where it lies and on which
	// machines, how it stands to the hub's entries, what differs from the
	// version it is compared with, its files to read, and the import. An
	// item the machines differ on names its other contents and shows what
	// this one has other than the next. Read again whenever the hub says
	// the harness changed.
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import { untrack } from 'svelte';
	import { afterNavigate } from '$app/navigation';
	import { page } from '$app/state';
	import { access } from '#lib/access.svelte.js';
	import { ApiError, Unauthorized } from '#lib/api/client.js';
	import {
		fetchHarness,
		fetchHarnessEntry,
		fetchHarnessFound,
		fetchHarnessFoundCopy
	} from '#lib/api/index.js';
	import type {
		HarnessEntry,
		HarnessFile,
		HarnessFound,
		HarnessFoundCopy,
		HarnessFoundView
	} from '#lib/api/types.js';
	import FilesView from '#lib/components/harness/FilesView.svelte';
	import FoundBadge from '#lib/components/harness/FoundBadge.svelte';
	import ImportDialog from '#lib/components/harness/ImportDialog.svelte';
	import VersionDiff from '#lib/components/harness/VersionDiff.svelte';
	import Warnings from '#lib/components/harness/Warnings.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { fmtBytes, fmtDuration, plural } from '#lib/format.js';
	import { UNREAD_WHY, whenText } from '#lib/harness.js';
	import {
		FOUND_KIND_LABEL,
		copyState,
		foundHref,
		foundPath,
		foundPlace,
		importable,
		sizeText
	} from '#lib/harness-found.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';

	/** The copy's number; NaN for an address that names none. */
	const id = $derived(/^\d+$/.test(page.params.id ?? '') ? Number(page.params.id) : NaN);

	/** The list the page was opened from, with its filters: where "back" goes. */
	let back = $state('/harness?tab=disk');
	afterNavigate(({ from }) => {
		const url = from?.url;
		if (url && (url.pathname === '/harness' || url.pathname.startsWith('/projects/')))
			back = url.pathname + url.search;
	});

	let view = $state.raw<HarnessFoundView | null>(null);
	/** The hub's entries, for the import's form; null where they did not come. */
	let entries = $state.raw<HarnessEntry[] | null>(null);
	/** What lies on disk, for the import's form (the names that are other
	 * files'); null where it did not come. */
	let found = $state.raw<HarnessFound[] | null>(null);
	/** Whether the entries and what lies on disk were answered, with them or
	 * without: the import's form is filled once, when it opens, and waits. */
	let asked = $state(false);
	let error = $state('');
	/** The hub has no such copy for this key. An address that names none
	 * (`id` NaN) is missing without asking. */
	let missing = $state(false);
	/** The copy went from the machines while the page showed it. */
	let gone = $state(false);
	/** The files of the hub's version the copy differs from; null until read. */
	let against = $state.raw<{ entry: number; version: number; files: HarnessFile[] } | null>(null);
	/** Another content the machines have of the item, to compare with: its
	 * copy's id, its machines and its files; null until read, or with none. */
	let beside = $state.raw<{ id: number; machines: string[]; files: HarnessFile[] } | null>(null);
	/** The copy the import dialog is open for: as it was when it opened. */
	let picks = $state.raw<{ item: HarnessFound; copy: HarnessFoundCopy }[] | null>(null);

	const item = $derived(view?.found);
	const copy = $derived(view?.copy);
	const standing = $derived(copy?.standing);
	const others = $derived((item?.copies ?? []).filter((one) => one.id !== copy?.id));
	const ago = (at: number) => `${fmtDuration(Math.max(0, live.now - at))} ago`;

	async function load() {
		const of = id;
		if (Number.isNaN(of)) return;
		// NOTE: beside the copy and without it: the form proposes without them too
		void Promise.allSettled([fetchHarness(false), fetchHarnessFound()]).then(([kept, lying]) => {
			entries = kept.status === 'fulfilled' ? kept.value.entries : null;
			found = lying.status === 'fulfilled' ? lying.value.found : null;
			asked = true;
		});
		try {
			const got = await fetchHarnessFoundCopy(of);
			// NOTE: an answer that comes after the page went on to another copy is not this copy's
			if (of !== id) return;
			view = got;
			error = '';
			missing = false;
			gone = false;
			const s = got.copy.standing;
			if (s.is !== 'differs' || got.copy.problem !== null) against = null;
			else if (against?.entry !== s.entry || against.version !== s.version) {
				const hub = await fetchHarnessEntry(s.entry, s.version);
				if (of === id) against = { entry: s.entry, version: s.version, files: hub.files };
			}
			// NOTE: the content most machines have, else the next one: what "differs between machines" is about
			const other = got.found.copies.find((one) => one.id !== of && one.problem === null);
			if (!other || got.copy.problem !== null) beside = null;
			else if (beside?.id !== other.id) {
				const theirs = await fetchHarnessFoundCopy(other.id);
				if (of === id) beside = { id: other.id, machines: other.machines, files: theirs.files };
			}
		} catch (e) {
			if (of !== id) return;
			if (e instanceof Unauthorized) live.needToken = true;
			else if (e instanceof ApiError && e.status === 404) {
				if (view) gone = true;
				else missing = true;
			} else error = (e as Error).message;
		}
	}

	$effect(() => {
		void id;
		void live.harness;
		if (live.ready && access.can('harness:read')) untrack(load);
	});
	$effect(() => {
		void id;
		untrack(() => {
			view = null;
			against = null;
			beside = null;
			picks = null;
			error = '';
			missing = false;
			gone = false;
		});
	});
</script>

<svelte:head>
	<title>{item ? item.path : 'On disk'} · Harness · ccdash</title>
</svelte:head>

<div class="mx-auto flex max-w-5xl min-w-0 flex-col gap-3 p-3 sm:p-4">
	<a
		href={back}
		class="inline-flex w-fit items-center gap-1 text-xs text-muted-foreground hover:text-foreground"
		data-testid="found-back"
	>
		<ArrowLeftIcon class="size-3.5" aria-hidden="true" />
		{back.startsWith('/harness') ? 'Harness, on disk' : 'Instructions & skills'}
	</a>

	{#if missing || Number.isNaN(id)}
		<p class="text-sm text-muted-foreground" data-testid="found-missing">
			No machine has this any more, or this key does not see it: a file that changes on disk is
			another copy. <a href={back} class="underline underline-offset-2"
				>What the machines have now</a
			>.
		</p>
	{:else if !view || !item || !copy || !standing}
		<p class="text-sm text-muted-foreground">{error || 'Loading…'}</p>
	{:else}
		<header class="flex flex-wrap items-start gap-x-4 gap-y-2">
			<div class="flex min-w-0 flex-1 flex-col gap-1">
				<h1 class="flex flex-wrap items-center gap-2">
					<span class="font-mono text-lg font-semibold break-all">{foundPath(item)}</span>
					<span class="rounded-full border px-2 py-0.5 text-xs">{FOUND_KIND_LABEL[item.kind]}</span>
					{#if item.workspace === null}
						<span class="rounded-full border px-2 py-0.5 text-xs">Everywhere</span>
					{:else}
						<a
							href="{projectHref(item.workspace, item.project)}?tab=harness"
							class="rounded-full border px-2 py-0.5 text-xs hover:bg-muted"
							title="The instructions and skills of {item.project ??
								live.wsName(item.workspace ?? '')}"
							>{item.project
								? foundPlace(item)
								: `Workspace ${live.wsName(item.workspace ?? '')}`}</a
						>
					{/if}
					<FoundBadge state={copyState(copy)} />
				</h1>
				<p class="text-xs text-muted-foreground">
					On {copy.machines.join(', ')} · seen {ago(copy.seen_at)}
					{#if copy.problem === null}
						· {sizeText(copy)}, {fmtBytes(copy.bytes)} ·
						{#if copy.applies.when === 'unread'}
							<span title={UNREAD_WHY}>when Claude has it is not known</span>
						{:else}
							Claude has it {whenText(copy.applies)}{item.project && copy.applies.when === 'paths'
								? `, from ${item.project}/`
								: ''}
						{/if}
					{/if}
				</p>
				{#if copy.link}
					<p class="text-xs text-muted-foreground" data-testid="found-link">
						A link to <span class="font-mono break-all">{copy.link}</span>{copy.link.startsWith(
							'/nix/store/'
						)
							? ': something else writes this file.'
							: '.'}
					</p>
				{/if}
			</div>
			{#if importable(copy) && !gone}
				<Button
					size="sm"
					needs="harness:write"
					disabled={!asked}
					data-testid="found-import"
					onclick={() => (picks = [{ item, copy }])}
				>
					Import…
				</Button>
			{/if}
		</header>

		{#if gone}
			<p class="rounded-md border border-warning/60 bg-warning/10 p-2 text-sm" role="status">
				No machine has this content any more: the file changed on disk or went. <a
					href={back}
					class="underline underline-offset-2">What the machines have now</a
				>.
			</p>
		{/if}
		{#if error}
			<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
				{error}
			</p>
		{/if}

		<p class="text-sm" data-testid="found-standing">
			{#if copy.problem !== null}
				It was not read on its machine: {copy.problem}
			{:else if standing.is === 'absent'}
				The hub keeps no entry of this yet.
			{:else if standing.is === 'same'}
				The hub holds exactly this: version {standing.version} of
				<a href="/harness/{standing.entry}" class="font-mono underline underline-offset-2"
					>{standing.name}</a
				>.
			{:else if standing.is === 'waiting'}
				This waits in the hub as a draft: version {standing.version} of
				<a
					href="/harness/{standing.entry}?tab=drafts&version={standing.version}"
					class="font-mono underline underline-offset-2">{standing.name}</a
				>.
			{:else}
				It differs from version {standing.version} of
				<a href="/harness/{standing.entry}" class="font-mono underline underline-offset-2"
					>{standing.name}</a
				>, which the hub compares it with. An import makes a draft of that entry.
			{/if}
			{#if copy.problem !== null && standing.is !== 'absent'}
				The hub has an entry it belongs to:
				<a href="/harness/{standing.entry}" class="font-mono underline underline-offset-2"
					>{standing.name}</a
				>.
			{/if}
		</p>

		{#if others.length}
			<section
				class="flex flex-col gap-1 rounded-lg border border-critical/40 bg-critical/5 p-2"
				data-testid="found-others"
			>
				<h2 class="px-1 text-sm font-semibold">
					The machines have {plural(item.copies.length, 'content')} of this file
				</h2>
				<ul class="divide-y divide-border/60">
					{#each item.copies as one (one.id)}
						<li class="flex flex-wrap items-center gap-x-2 gap-y-1 px-1 py-1.5 text-sm">
							{#if one.id === copy.id}
								<span class="font-medium">{one.machines.join(', ')}</span>
								<span class="text-xs text-muted-foreground">shown here</span>
							{:else}
								<a href={foundHref(one)} class="font-medium underline underline-offset-2"
									>{one.machines.join(', ')}</a
								>
							{/if}
							<span class="text-xs text-muted-foreground"
								>{sizeText(one)} · seen {ago(one.seen_at)}</span
							>
							<FoundBadge state={copyState(one)} class="ml-auto" />
						</li>
					{/each}
				</ul>
				<p class="px-1 text-xs text-muted-foreground">
					An import takes one of them: open the one that is right and import it there.
				</p>
			</section>
		{/if}

		<Warnings warnings={view.warnings} />

		{#if against && standing.is === 'differs'}
			<section class="flex flex-col gap-2" data-testid="found-diff">
				<h2 class="text-sm font-semibold">
					What the disk has other than version {against.version}
				</h2>
				<VersionDiff
					before={against.files}
					after={view.files}
					from="version {against.version} in the hub"
				/>
			</section>
		{/if}

		{#if beside}
			<section class="flex flex-col gap-2" data-testid="found-beside">
				<h2 class="text-sm font-semibold">
					What {copy.machines.join(', ')}
					{copy.machines.length === 1 ? 'has' : 'have'} other than
					{beside.machines.join(', ')}
				</h2>
				<VersionDiff
					before={beside.files}
					after={view.files}
					from="what {beside.machines.join(', ')} {beside.machines.length === 1 ? 'has' : 'have'}"
				/>
			</section>
		{/if}

		{#if view.files.length}
			<section class="flex flex-col gap-2">
				<h2 class="text-sm font-semibold">
					{view.files.length === 1 ? 'Its text' : `Its ${view.files.length} files`}, as the hub
					would keep {view.files.length === 1 ? 'it' : 'them'}
				</h2>
				<FilesView
					files={view.files}
					main={view.files.find((file) => file.path === 'SKILL.md')?.path ??
						view.files[0]?.path ??
						''}
				/>
			</section>
		{/if}

		<ImportDialog {picks} {entries} {found} onclose={() => (picks = null)} ondone={load} />
	{/if}
</div>
