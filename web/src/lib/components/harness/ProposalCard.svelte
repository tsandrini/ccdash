<script lang="ts">
	// A proposal of a session (or a machine) as a card like an approval: what
	// it changes and why, the difference from what is published, and Publish
	// or Reject, with a note Claude reads. It stops no session, so it folds
	// to its first line. One that clashes with what was published since is
	// decided on its page, where the two can be brought together.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import { untrack } from 'svelte';
	import { access, needs } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchHarnessEntry, publishHarness, rejectHarness } from '#lib/api/index.js';
	import type { HarnessView } from '#lib/api/types.js';
	import Clock from '#lib/components/app/Clock.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Textarea } from '#lib/components/ui/textarea/index.js';
	import { behindText, isStale, placeOf, refusalText } from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';
	import { proposals } from '#lib/proposals.svelte.js';
	import { NOTE_BYTES, noteBytes, proposalTitle, type Waiting } from '#lib/proposals.js';
	import { label } from '#lib/session.js';
	import { cn } from '#lib/utils.js';
	import VersionDiff from './VersionDiff.svelte';
	import Warnings from './Warnings.svelte';
	import Who from './Who.svelte';

	let {
		waiting,
		count = 1,
		from = false,
		fold = false
	}: {
		waiting: Waiting;
		/** How many wait where the card stands: it is the first of them. */
		count?: number;
		/** Says which session it is from: on a page that is not that session's. */
		from?: boolean;
		/** Starts as its first line alone: where many stand. Nothing is read
		 * until it is opened. */
		fold?: boolean;
	} = $props();

	const entry = $derived(waiting.entry);
	const draft = $derived(waiting.draft);
	const published = $derived(entry.published?.version ?? null);
	const stale = $derived(isStale(draft, entry));
	/** Decided on its page: what publishing it takes away is said there. */
	const elsewhere = $derived((stale && published !== null) || entry.removed_at !== null);
	const href = $derived(`/harness/${entry.id}?tab=drafts&version=${draft.version}`);
	const key = $derived(`${entry.id}/${draft.version}/${published}`);
	const session = $derived(
		from && draft.origin.kind === 'session'
			? live.list.find((s) => s.id === draft.origin.detail)
			: undefined
	);

	/** The draft and what it is compared with, as read for `key`. */
	let read = $state.raw<{ key: string; own: HarnessView; before: HarnessView | null } | null>(null);
	/** Whether it is folded, and the note being typed: a card that goes and
	 * comes back finds them again. */
	const card = $derived(
		proposals.card(
			waiting,
			untrack(() => fold)
		)
	);
	let busy = $state(false);
	let error = $state('');
	/** The note as it is sent; null while none is being written. */
	const note = $derived(card.noteOpen ? card.note.trim() : null);
	const tooLong = $derived(note !== null && noteBytes(note) > NOTE_BYTES);
	const shown = $derived(read?.key === key ? read : null);

	$effect(() => {
		const [asked, id, version, against] = [key, entry.id, draft.version, published];
		if (card.folded || read?.key === asked) return;
		error = '';
		Promise.all([
			fetchHarnessEntry(id, version),
			against === null ? null : fetchHarnessEntry(id, against)
		])
			.then(([own, before]) => {
				if (asked === key) read = { key: asked, own, before };
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				// NOTE: a draft that was merged meanwhile has another number: the list has it next
				else if (asked === key) error = refusalText(e);
			});
	});

	async function decide(run: () => Promise<unknown>) {
		if (busy || !shown) return;
		busy = true;
		error = '';
		try {
			await run();
			await proposals.load();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = refusalText(e);
			void proposals.load();
		} finally {
			busy = false;
		}
	}
	const publish = () =>
		decide(() => publishHarness(entry.id, draft.version, { over: null, back: false }));
	const reject = () => decide(() => rejectHarness(entry.id, draft.version, note || undefined));
</script>

<div
	class="flex min-w-0 flex-col gap-2 rounded-lg border bg-card p-3 text-sm"
	role="group"
	aria-label={proposalTitle(waiting)}
	data-testid="proposal"
>
	<div class="flex min-w-0 items-center gap-2">
		<button
			type="button"
			class="flex min-w-0 items-center gap-1.5 text-left"
			aria-expanded={!card.folded}
			data-testid="proposal-fold"
			onclick={() => (card.folded = !card.folded)}
		>
			<ChevronDownIcon
				class={cn('size-4 shrink-0 transition-transform', card.folded && '-rotate-90')}
				aria-hidden="true"
			/>
			<strong class="min-w-0 truncate"
				>{proposalTitle(waiting)} <span class="font-mono">{entry.name}</span></strong
			>
		</button>
		{#if count > 1}<span class="text-xs whitespace-nowrap text-muted-foreground">1 of {count}</span
			>{/if}
		<Clock since={draft.created_at} class="ml-auto shrink-0 text-xs" />
	</div>

	{#if !card.folded}
		<p class="flex flex-wrap items-baseline gap-x-2 text-xs text-muted-foreground">
			<span class="font-mono break-all">{placeOf(entry)}</span>
			<span
				>{entry.scope.at === 'everywhere'
					? 'Every workspace'
					: `Workspace ${live.wsName(entry.scope.workspace)}`}</span
			>
			{#if session}
				<a href="/sessions/{session.id}" class="underline-offset-2 hover:underline"
					>from {label(session)}</a
				>
			{:else if from && draft.origin.kind === 'session'}
				<span>from <Who origin={draft.origin} /></span>
			{/if}
		</p>
		{#if draft.note}
			<p class="rounded-md bg-muted px-2 py-1.5 text-xs whitespace-pre-wrap">{draft.note}</p>
		{/if}
		{#if elsewhere}
			<p
				class="rounded-md border border-warning/60 bg-warning/10 p-2 text-xs"
				role="alert"
				data-testid="proposal-elsewhere"
			>
				{#if entry.removed_at !== null}
					The entry was removed: publishing this brings it back.
				{:else}
					Version {published} was published since.
					{behindText(shown?.own.behind.find((one) => one.version === draft.version))}
				{/if}
				Open it to decide.
			</p>
		{/if}
		{#if shown}
			<Warnings warnings={shown.own.warnings} />
			<div class="max-h-[min(22rem,40vh)] overflow-auto" data-testid="proposal-diff">
				<VersionDiff
					before={shown.before?.files ?? []}
					after={shown.own.files}
					from={published !== null ? `version ${published}, the published one` : 'nothing'}
				/>
			</div>
		{:else if !error}
			<p class="text-xs text-muted-foreground">Reading what it changes…</p>
		{/if}

		<div class="flex flex-wrap items-center justify-end gap-2">
			{#if !card.noteOpen && draft.origin.kind === 'session'}
				<button
					type="button"
					class="mr-auto text-xs text-muted-foreground underline disabled:opacity-50"
					data-testid="proposal-note-open"
					onclick={() => (card.noteOpen = true)}
					{...needs('harness:publish')}>Reject with a note</button
				>
			{/if}
			<Button variant="ghost" size="sm" {href} data-testid="proposal-open">Open</Button>
			{#if !card.noteOpen}
				<Button
					variant="outline"
					size="sm"
					disabled={busy || !shown}
					needs="harness:publish"
					data-testid="proposal-reject"
					onclick={reject}>Reject</Button
				>
			{/if}
			{#if !elsewhere}
				<Button
					size="sm"
					disabled={busy || !shown}
					needs="harness:publish"
					data-testid="proposal-publish"
					onclick={publish}>Publish</Button
				>
			{/if}
		</div>
		{#if card.noteOpen}
			<div class="flex flex-col gap-2">
				<Textarea
					bind:value={card.note}
					rows={2}
					placeholder="What should Claude propose instead? It reads this with its next prompt."
					aria-label="Note for Claude"
					data-testid="proposal-note"
				/>
				{#if tooLong}
					<p class="text-xs text-critical" role="alert" data-testid="proposal-note-long">
						Too long for one message: shorten it by about {noteBytes(note ?? '') - NOTE_BYTES} characters.
					</p>
				{/if}
				<div class="flex justify-end gap-2">
					<Button variant="ghost" size="sm" onclick={() => (card.noteOpen = false)}>Cancel</Button>
					<Button
						size="sm"
						disabled={busy || !shown || !note || tooLong}
						needs="harness:publish"
						data-testid="proposal-note-send"
						onclick={reject}>Reject with this note</Button
					>
				</div>
			</div>
		{/if}
		{#if !access.can('harness:publish')}
			<p class="text-xs text-muted-foreground">This key may read it, not decide it.</p>
		{/if}
	{/if}
	{#if error}<p class="text-xs text-destructive" role="alert">{error}</p>{/if}
</div>
