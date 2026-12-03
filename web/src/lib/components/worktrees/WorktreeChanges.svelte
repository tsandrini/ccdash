<script lang="ts">
	// What a worktree holds that its base checkout lacks: the changed files
	// with their size of change, each opening its diff. Read on the
	// worktree's machine when its report changes (`stamp`): the machine
	// reports a moment after a session's tool touched the worktree, so
	// nothing here asks on a timer. The files alone are read while no diff
	// is open, the diff with them once one is. A file that changed between
	// two readings is marked for a while. Nothing of it is kept.
	import { untrack } from 'svelte';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import FoldVerticalIcon from '@lucide/svelte/icons/fold-vertical';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import UnfoldVerticalIcon from '@lucide/svelte/icons/unfold-vertical';
	import type { Changes } from '#lib/api/types.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchWorktreeChanges } from '#lib/api/index.js';
	import CodeBlock from '#lib/components/session/CodeBlock.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { fmtDuration, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { cn } from '#lib/utils.js';
	import { diffFiles } from '#lib/worktrees.js';

	let {
		host,
		path,
		stamp = '',
		watch = false,
		expanded = false
	}: {
		host: string;
		path: string;
		/** Changes when the machine reports the worktree changed: read again. */
		stamp?: string;
		/** A session works in it now: said beside the heading. */
		watch?: boolean;
		/** Every file's diff is open from the start (the worktree's page). */
		expanded?: boolean;
	} = $props();

	/** A refused reading is asked again after this long, this many times: a
	 * machine that just linked may not answer its first request. */
	const RETRY_MS = 3000;
	const RETRIES = 2;
	/** How long a file counts as just changed. */
	const FRESH_MS = 60_000;
	/** Lines of one file's diff shown before the rest is cut. */
	const FILE_LINES = 1500;

	let changes = $state.raw<Changes | null>(null);
	let loading = $state(false);
	let error = $state('');
	/** When a file's change was last seen to differ, by path. */
	let touched = $state<Record<string, number>>({});
	/** Files whose diff the reader opened or closed, by path. */
	let opened = $state<Record<string, boolean>>({});
	let reading = false;
	/** Asked for while a reading was on its way: read once more after it. */
	let again = false;
	/** The reading shown has the diff, not the files alone. */
	let withDiff = $state(false);
	/** A change came while the page was hidden: read when it shows again. */
	let stale = false;
	let shown = '';
	let retries = 0;
	let retry: ReturnType<typeof setTimeout> | undefined;

	const offline = $derived(!live.connected(host));
	// NOTE: by value: the caller's worktree is a new object at every report of its machine
	const target = $derived(`${host}\n${path}`);
	const mark = $derived(stamp);
	/** A diff is to be shown: the reading needs it. */
	const whole = $derived(expanded || Object.values(opened).some(Boolean));

	const sign = (c: Changes) => `${c.base}\n${c.truncated}\n${JSON.stringify(c.files)}\n${c.diff}`;
	const size = (f: Changes['files'][number]) => `${f.status}:${f.added}:${f.removed}`;

	async function load() {
		// NOTE: nothing asks on a timer, so a change that comes during a reading is read after it
		if (reading) {
			again = true;
			return;
		}
		reading = true;
		loading = true;
		const asked = target;
		const diff = whole;
		try {
			const next = await fetchWorktreeChanges(host, path, diff);
			if (target !== asked) return;
			if (changes && shown === asked) {
				const before = Object.fromEntries(changes.files.map((f) => [f.path, f]));
				const now = Date.now();
				for (const f of next.files) {
					const was = before[f.path];
					// NOTE: a file without numbers in one kind of reading may have them in the other
					const unsure = diff !== withDiff && (was?.added === null || f.added === null);
					if (!was || (size(was) !== size(f) && !unsure)) touched[f.path] = now;
				}
			}
			// NOTE: an unchanged answer leaves the open diffs as they are
			if (!changes || shown !== asked || sign(changes) !== sign(next)) changes = next;
			withDiff = diff;
			shown = asked;
			error = '';
			retries = 0;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = e instanceof Error ? e.message : String(e);
			if (retries < RETRIES && target === asked) {
				retries++;
				clearTimeout(retry);
				retry = setTimeout(() => {
					if (target === asked && !offline) load();
				}, RETRY_MS);
			}
		} finally {
			reading = false;
			loading = false;
			if (again) {
				again = false;
				if (!offline) load();
			}
		}
	}

	/** Reads it now, or once the page shows again. */
	function wanted() {
		if (document.visibilityState === 'visible') load();
		else stale = true;
	}

	// Another worktree: nothing of the last one stays.
	$effect(() => {
		void target;
		changes = null;
		touched = {};
		opened = {};
		error = '';
		retries = 0;
		withDiff = false;
		return () => clearTimeout(retry);
	});

	$effect(() => {
		void target;
		void mark;
		if (live.ready && !offline) untrack(wanted);
	});

	// A diff was opened and the reading shown has none: read the whole.
	$effect(() => {
		if (whole && !withDiff && live.ready && !offline) untrack(load);
	});

	$effect(() => {
		const seen = () => {
			if (!stale || document.visibilityState !== 'visible') return;
			stale = false;
			if (!offline) load();
		};
		document.addEventListener('visibilitychange', seen);
		return () => document.removeEventListener('visibilitychange', seen);
	});

	const diffs = $derived(
		Object.fromEntries(diffFiles(changes?.diff ?? '').map((f) => [f.path, f.text]))
	);
	const totals = $derived(
		(changes?.files ?? []).reduce(
			(sum, f) => ({ added: sum.added + (f.added ?? 0), removed: sum.removed + (f.removed ?? 0) }),
			{ added: 0, removed: 0 }
		)
	);
	const isOpen = (file: string) => opened[file] ?? expanded;
	/** Whether a file has a diff to open: known from the diff once it is read,
	 * before that from its numbers (a file without them has no text). */
	const canOpen = (f: Changes['files'][number]) =>
		withDiff ? Boolean(diffs[f.path]) : f.added !== null;
	/** The files that have a diff to open. */
	const openable = $derived((changes?.files ?? []).filter(canOpen));
	const anyOpen = $derived(openable.some((f) => isOpen(f.path)));
	/** Opens every file's diff, or folds them all. */
	const setAll = (open: boolean) =>
		(opened = Object.fromEntries(openable.map((f) => [f.path, open])));
	const fresh = (file: string) => {
		const at = touched[file];
		return at !== undefined && live.now - live.skew - at < FRESH_MS ? at : null;
	};
	/** A file's diff from its first hunk on (its name is the row), cut when long. */
	const cut = (text: string) => {
		const hunk = text.indexOf('\n@@');
		const body = hunk < 0 ? text : text.slice(hunk + 1);
		const lines = body.split('\n');
		return lines.length > FILE_LINES
			? `${lines.slice(0, FILE_LINES).join('\n')}\n… ${lines.length - FILE_LINES} more lines`
			: body;
	};
</script>

<section class="flex min-w-0 flex-col gap-2" data-testid="worktree-changes">
	<span class="flex flex-wrap items-center gap-x-2 gap-y-1">
		<h2 class="text-base font-semibold">Changes</h2>
		{#if changes}
			<span class="text-sm text-muted-foreground">
				{plural(changes.files.length, 'file')} ·
				<span class="text-[var(--working)]">+{totals.added}</span>
				<span class="text-destructive">−{totals.removed}</span>
				· since {changes.base}
			</span>
		{/if}
		{#if watch && !offline}
			<span
				class="inline-flex items-center gap-1 text-xs text-muted-foreground"
				title="A session works in it: read again a moment after each of its tools"
			>
				<i class="inline-block size-1.5 animate-pulse rounded-full bg-working" aria-hidden="true"
				></i>
				live
			</span>
		{/if}
		<span class="ml-auto"></span>
		{#if openable.length > 1}
			<Button
				variant="ghost"
				size="sm"
				data-testid="changes-fold"
				title={anyOpen ? 'Fold every file' : "Open every file's diff"}
				onclick={() => setAll(!anyOpen)}
			>
				{#if anyOpen}
					<FoldVerticalIcon class="size-4" aria-hidden="true" /> Collapse all
				{:else}
					<UnfoldVerticalIcon class="size-4" aria-hidden="true" /> Expand all
				{/if}
			</Button>
		{/if}
		<Button variant="ghost" size="sm" disabled={loading || offline} onclick={load}>
			<RefreshCwIcon class="size-4 {loading && !watch ? 'animate-spin' : ''}" aria-hidden="true" />
			Read again
		</Button>
	</span>
	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{/if}
	{#if !changes}
		<p class="text-sm text-muted-foreground">
			{offline
				? `${host} is offline: its files cannot be read now.`
				: loading
					? `Reading it on ${host}…`
					: 'Not read yet.'}
		</p>
	{:else if !changes.files.length}
		<p class="text-sm text-muted-foreground">Nothing here that its base checkout lacks.</p>
	{:else}
		{#if changes.truncated}
			<p class="text-sm text-muted-foreground">
				There is more than is shown: the diff is cut at 512 kB and large new files are listed
				without their content.
			</p>
		{/if}
		<ul class="flex min-w-0 flex-col text-sm">
			{#each changes.files as f (f.path)}
				{@const diff = diffs[f.path]}
				{@const at = fresh(f.path)}
				<li class="min-w-0 border-t first:border-t-0">
					<button
						type="button"
						class="flex w-full min-w-0 items-baseline gap-2 rounded px-1 py-1 text-left hover:bg-accent/40 disabled:hover:bg-transparent"
						aria-expanded={isOpen(f.path)}
						disabled={!canOpen(f)}
						title={canOpen(f) ? undefined : 'No text to show for this file'}
						onclick={() => (opened[f.path] = !isOpen(f.path))}
					>
						<ChevronRightIcon
							class={cn(
								'size-3.5 shrink-0 self-center text-muted-foreground transition-transform',
								isOpen(f.path) && canOpen(f) && 'rotate-90',
								!canOpen(f) && 'opacity-0'
							)}
							aria-hidden="true"
						/>
						<span class="w-14 shrink-0 text-xs text-muted-foreground">{f.status}</span>
						<span class="min-w-0 truncate font-mono text-xs" title={f.path}>{f.path}</span>
						{#if at}
							<span
								class="inline-flex shrink-0 items-center gap-1 text-xs text-[var(--working)]"
								data-testid="changed-now"
							>
								<i class="inline-block size-1.5 rounded-full bg-working" aria-hidden="true"></i>
								{fmtDuration(Math.max(0, live.now - live.skew - at))} ago
							</span>
						{/if}
						<span class="ml-auto shrink-0 font-mono text-xs">
							{#if f.added === null}
								<span class="text-muted-foreground">no text</span>
							{:else}
								<span class="text-[var(--working)]">+{f.added}</span>
								<span class="text-destructive">−{f.removed ?? 0}</span>
							{/if}
						</span>
					</button>
					{#if diff && isOpen(f.path)}
						<CodeBlock code={cut(diff)} lang="diff" class="mt-0 mb-2" bodyClass="max-h-[70vh]" />
					{:else if !withDiff && isOpen(f.path) && canOpen(f)}
						<p class="px-6 pb-2 text-xs text-muted-foreground">Reading its diff on {host}…</p>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
</section>
