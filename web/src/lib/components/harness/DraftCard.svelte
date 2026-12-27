<script lang="ts">
	// One draft that waits: who made it and what it says it changes, what
	// the hub says of its files, and its difference from the version that
	// is published, with the buttons that decide it. Publishing and
	// rejecting are the publisher's; whoever made a draft may take it back.
	import type { HarnessBehind, HarnessEntry, HarnessVersion } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { fmtDuration, fmtStamp } from '#lib/format.js';
	import { behindText, fromBeforeRemoval, isStale, type Loaded } from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';
	import { cn } from '#lib/utils.js';
	import VersionDiff from './VersionDiff.svelte';
	import Warnings from './Warnings.svelte';
	import { fromText } from '#lib/harness-found.js';
	import Who from './Who.svelte';

	let {
		entry,
		draft,
		own,
		against,
		behind,
		mine = false,
		marked = false,
		busy = false,
		onpublish,
		onreject,
		onwithdraw,
		onedit
	}: {
		entry: HarnessEntry;
		draft: HarnessVersion;
		/** The draft's files and warnings, once read. */
		own: Loaded | undefined;
		/** The published version's files, once read; null when there is none. */
		against: Loaded | null | undefined;
		/** Why it could not be merged with the published version. */
		behind?: HarnessBehind;
		/** This device made it: it may take it back. */
		mine?: boolean;
		/** The draft the address names. */
		marked?: boolean;
		busy?: boolean;
		onpublish: () => void;
		onreject: () => void;
		onwithdraw: () => void;
		onedit: () => void;
	} = $props();

	const published = $derived(entry.published?.version ?? null);
	const stale = $derived(isStale(draft, entry));
	const before = $derived(fromBeforeRemoval(draft, entry));
</script>

<article
	id="draft-{draft.version}"
	class={cn(
		'flex min-w-0 flex-col gap-2 rounded-lg border bg-card p-3',
		marked && 'border-primary ring-1 ring-primary/40'
	)}
	data-testid="harness-draft"
>
	<header class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
		<h3 class="text-sm font-semibold">Version {draft.version}</h3>
		<span class="min-w-0 flex-1 text-sm">{draft.note || 'no note'}</span>
		<span
			class="text-xs whitespace-nowrap text-muted-foreground"
			title={fmtStamp(draft.created_at)}
		>
			<Who origin={draft.origin} /> · {fmtDuration(Math.max(0, live.now - draft.created_at))} ago
		</span>
	</header>
	{#if draft.found}
		<p class="text-xs text-muted-foreground" data-testid="harness-draft-from">
			Imported as it lay on disk: <span class="font-mono break-all">{fromText(draft.found)}</span>
		</p>
	{/if}

	{#if draft.origin.kind === 'machine' && entry.removed_at === null}
		<p class="text-xs text-muted-foreground" data-testid="harness-draft-machine">
			The files on {draft.origin.detail ?? 'the machine'} were changed there, and stay as they are until
			this is decided. Publishing takes the change to every machine; rejecting writes the published text
			back over it.
		</p>
	{/if}

	{#if draft.merged !== null && !stale}
		<p class="text-xs text-muted-foreground" data-testid="harness-merged">
			Version {draft.merged} was published after this was made: ccdash merged the two, and the difference
			below is what this one changes of it.
		</p>
	{/if}

	{#if stale && published !== null}
		<p
			class="rounded-md border border-warning/60 bg-warning/10 p-2 text-xs"
			role="alert"
			data-testid="harness-stale"
		>
			{#if draft.base === null}
				Made from nothing, and version {published} is published.
			{:else}
				Made from version {draft.base}, and version {published} was published since.
			{/if}
			{behindText(behind)}
			The difference below is against version {published}: what it removes of that version is lost
			if this is published.
		</p>
	{/if}
	{#if entry.removed_at !== null}
		<p class="rounded-md border border-critical/50 bg-critical/5 p-2 text-xs" role="alert">
			{#if before}
				The entry was removed after this draft was made.
			{:else}
				The entry is removed.
			{/if}
			Publishing this brings it back.
		</p>
	{/if}

	{#if !own || against === undefined}
		<p class="text-sm text-muted-foreground">Reading its files…</p>
	{:else}
		<Warnings warnings={own.warnings} />
		<VersionDiff
			before={against?.files ?? []}
			after={own.files}
			from={published !== null ? `version ${published}, the published one` : 'nothing'}
		/>
	{/if}

	<footer class="flex flex-wrap items-center gap-2">
		<Button
			size="sm"
			disabled={busy || !own}
			needs="harness:publish"
			data-testid="harness-publish"
			onclick={onpublish}
		>
			{stale && published !== null ? `Publish over version ${published}…` : 'Publish…'}
		</Button>
		<Button
			size="sm"
			variant="outline"
			disabled={busy}
			needs="harness:publish"
			data-testid="harness-reject"
			onclick={onreject}
		>
			Reject
		</Button>
		{#if mine}
			<Button
				size="sm"
				variant="ghost"
				disabled={busy}
				needs="harness:write"
				data-testid="harness-withdraw"
				onclick={onwithdraw}
			>
				Withdraw
			</Button>
		{/if}
		<Button
			size="sm"
			variant="ghost"
			disabled={busy || !own}
			needs="harness:write"
			onclick={onedit}
		>
			Edit further
		</Button>
		<a
			href="/harness/{entry.id}?version={draft.version}"
			class="ml-auto text-xs text-muted-foreground underline-offset-2 hover:underline"
			>its text in full</a
		>
	</footer>
</article>
