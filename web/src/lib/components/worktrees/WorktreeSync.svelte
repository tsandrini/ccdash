<script lang="ts">
	// A worktree's place in the sync through the hub: whether it travels,
	// where every machine stands with it, its conflicts, and, once it was
	// removed on a machine, which copies are left and why. The rest of a
	// travelling worktree (history, held snapshots, overrides) is on its
	// unit's page.
	import { background, Unauthorized } from '#lib/api/client.js';
	import { fetchWorkspace, workspaceUnitOp, type WorkspaceView } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import StateChip from '#lib/components/workspace/StateChip.svelte';
	import WsConflicts from '#lib/components/workspace/WsConflicts.svelte';
	import { fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { short, unitHref } from '#lib/workspace.js';

	let { unit, host }: { unit: string | null; host: string } = $props();

	const POLL_MS = 3000;
	/** Why a worktree the hub knows of is no unit, by its state there. */
	const LEFT_OUT: Record<string, string> = {
		waiting: 'it is over the size a new directory is taken at: include it under Workspace',
		ignored: 'it was ignored under Workspace',
		excluded: "the configuration's globs leave it out"
	};

	let view = $state<WorkspaceView | null>(null);
	let error = $state('');
	let busy = $state(false);

	/** The copies that are left travel again, and the machine that removed
	 * it gets it back. */
	async function bringBack() {
		if (!unit) return;
		busy = true;
		try {
			await workspaceUnitOp(unit, { op: 'include', host: null, value: null });
			await load();
		} catch (e) {
			error = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	async function load() {
		try {
			view = await fetchWorkspace();
			error = '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}

	$effect(() => {
		if (!live.ready || !unit) return;
		load();
		const timer = setInterval(() => background(load), POLL_MS);
		return () => clearInterval(timer);
	});

	const row = $derived(view?.units.find((u) => u.unit === unit) ?? null);
	const leftOut = $derived(view?.new_dirs.find((n) => n.unit === unit) ?? null);
	const gone = $derived((unit && view?.removed[unit]) || null);
	const holders = $derived(Object.entries(gone?.holders ?? {}));
	/** This machine's worktree is a copy of the removed one. */
	const copy = $derived(holders.some(([name]) => name === host));
	const conflicts = $derived(view?.conflicts.filter((c) => c.unit === unit) ?? []);
	const held = $derived(view?.held.filter((h) => h.unit === unit) ?? []);
	const hosts = $derived(view?.hosts.filter((h) => h.status) ?? []);
</script>

<section class="flex flex-col gap-2" data-testid="worktree-sync">
	<span class="flex flex-wrap items-baseline gap-x-3">
		<h2 class="text-base font-semibold">Between machines</h2>
		{#if unit && row}
			<a class="text-sm text-muted-foreground hover:underline" href={unitHref(unit)}
				>its unit under Workspace</a
			>
		{/if}
	</span>
	{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
	{#if !unit}
		<p class="text-sm text-muted-foreground">
			It stays on {host}: a worktree travels from
			<code class="font-mono">.claude/worktrees/</code> of a repository under a workspace.
		</p>
	{:else if !view}
		<p class="text-sm text-muted-foreground">Asking the hub…</p>
	{:else if row}
		<ul class="flex flex-col gap-1.5">
			{#each hosts as h (h.host)}
				{@const s = row.hosts[h.host]}
				<li class="flex flex-col gap-1 rounded-md border px-2.5 py-1.5">
					<div class="flex flex-wrap items-center gap-2">
						<span class="text-sm font-medium">{h.host}</span>
						{#if h.host === host}<span class="text-xs text-muted-foreground">this one</span>{/if}
						<StateChip state={s?.state ?? null} />
						{#if s?.snapshot}
							<span class="font-mono text-xs text-muted-foreground">{short(s.snapshot)}</span>
						{/if}
						{#if !h.connected}<span class="text-xs text-muted-foreground">offline</span>{/if}
					</div>
					{#if s?.detail}<div class="text-xs text-muted-foreground">{s.detail}</div>{/if}
					{#each s?.diverged ?? [] as d (`${d.host}/${d.branch}`)}
						<div class="text-xs">
							<span class="font-mono">{d.branch.replace('refs/heads/', '')}</span> moved here and on
							{d.host}: <span class="font-mono">{short(d.local)}</span> here,
							<span class="font-mono">{short(d.remote)}</span> there
						</div>
					{/each}
				</li>
			{/each}
		</ul>
		{#if held.length}
			<p class="text-sm">
				A snapshot of it is held back on {held.map((h) => h.host).join(', ')}:
				<a class="hover:underline" href="/workspace/overview">decide under Workspace</a>.
			</p>
		{/if}
		{#if conflicts.length}
			<WsConflicts {conflicts} onchange={load} compact />
		{/if}
	{:else if gone}
		<p class="text-sm" data-testid="worktree-removed">
			{#if copy}
				Removed on <span class="font-medium">{gone.by}</span>
				{fmtStamp(gone.at)}. The copy on {host} goes too once nothing is lost with it.
			{:else}
				A worktree of this name was removed on <span class="font-medium">{gone.by}</span>
				{fmtStamp(gone.at)} and a copy of it is left elsewhere: this one stays on {host} until that copy
				is gone.
			{/if}
		</p>
		<ul class="flex flex-col gap-1.5">
			{#each holders as [name, why] (name)}
				<li class="flex flex-col gap-0.5 rounded-md border px-2.5 py-1.5">
					<div class="flex flex-wrap items-center gap-2">
						<span class="text-sm font-medium">{name}</span>
						{#if name === host}<span class="text-xs text-muted-foreground">this one</span>{/if}
						{#if why}
							<StateChip state="kept" />
						{:else}
							<span class="text-xs text-muted-foreground">has not let go of its copy yet</span>
						{/if}
					</div>
					{#if why}<div class="text-xs text-muted-foreground">Kept: {why}</div>{/if}
				</li>
			{/each}
		</ul>
		<div class="flex flex-wrap items-center gap-2">
			<Button
				size="xs"
				variant="outline"
				disabled={busy}
				needs="workspace:manage"
				onclick={bringBack}>Bring it back</Button
			>
			<span class="text-xs text-muted-foreground">
				The copies that are left travel again, and {gone.by} gets the worktree back.
			</span>
		</div>
	{:else if leftOut}
		<p class="text-sm text-muted-foreground">
			It stays where it is: {leftOut.reason ?? LEFT_OUT[leftOut.state] ?? leftOut.state}.
		</p>
	{:else}
		<p class="text-sm text-muted-foreground">
			It does not travel yet: {host} has not offered it to the hub.
		</p>
	{/if}
</section>
