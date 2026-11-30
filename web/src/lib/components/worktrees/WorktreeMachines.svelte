<script lang="ts">
	// The worktrees by machine: what each machine holds (how many, how much
	// of it is work, their size), how its worktree units stand in the sync
	// (in step, moving, conflicts, kept after a removal), and its copies one
	// per line. Below, where worktrees travel, their units as Workspace ›
	// Units shows them.
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import type { UnitState } from '#lib/api/types.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import UnitTable from '#lib/components/workspace/UnitTable.svelte';
	import { fmtBytes, fmtDuration, fmtStamp, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { cn } from '#lib/utils.js';
	import { bundleOf } from '#lib/workspace.js';
	import { useSyncView, useWorktrees } from '#lib/worktrees.svelte.js';
	import {
		machineChips,
		removable,
		standing,
		tasksOf,
		worktreeHref,
		type Copy
	} from '#lib/worktrees.js';

	let {
		ws = null,
		host = null
	}: {
		/** Only these workspaces'; null or empty for all. */
		ws?: string[] | null;
		/** Only this machine. */
		host?: string | null;
	} = $props();

	const MOVING: UnitState[] = ['ahead', 'behind', 'merging', 'seeding', 'creating'];

	const store = useWorktrees();
	const sync = useSyncView();

	const inWs = (workspace: string) => !ws?.length || ws.includes(workspace);
	// NOTE: a workspace is a bundle in the sync's unit ids, as on the Workspace page
	const units = $derived(
		(sync.view?.units ?? []).filter((u) => u.kind === 'worktree' && inWs(bundleOf(u.unit)))
	);
	/** Every copy's chip, as the task rows show it. */
	const chipOf = $derived.by(() => {
		const out: Record<string, { label: string; dot: string; busy: boolean; title: string }> = {};
		for (const t of tasksOf(store.copies))
			for (const c of machineChips(t)) if (c.copy) out[`${c.host}:${c.copy.path}`] = c;
		return out;
	});

	type Machine = {
		host: string;
		at: number;
		connected: boolean;
		copies: Copy[];
		work: number;
		bytes: number;
		/** Its worktree units by how they stand; null where nothing travels. */
		sync: { units: number; inStep: number; moving: number; conflicts: number; kept: number } | null;
	};

	const machines = $derived.by((): Machine[] =>
		(store.hosts ?? [])
			.filter((h) => !host || h.host === host)
			.map((h) => {
				const copies = h.worktrees
					.filter((w) => inWs(w.workspace))
					.map((w): Copy => ({ ...w, host: h.host, at: h.at }))
					.sort(
						(a, b) =>
							(a.project ?? '').localeCompare(b.project ?? '') || a.name.localeCompare(b.name)
					);
				const states = units
					.map((u) => u.hosts[h.host])
					.filter((s): s is NonNullable<typeof s> => !!s);
				return {
					host: h.host,
					at: h.at,
					connected: live.connected(h.host),
					copies,
					work: copies.filter((c) => !removable(c)).length,
					bytes: copies.reduce((sum, c) => sum + (c.size ?? 0), 0),
					sync: sync.view
						? {
								units: states.length,
								inStep: states.filter((s) => s.state === 'in_step').length,
								moving: states.filter((s) => MOVING.includes(s.state)).length,
								conflicts: states.reduce((sum, s) => sum + s.conflicts.length, 0),
								kept: copies.filter((c) => c.sync?.removed_on && c.sync.copy).length
							}
						: null
				};
			})
			.sort((a, b) => a.host.localeCompare(b.host))
	);
</script>

<div class="flex flex-col gap-5" data-testid="worktree-machines">
	{#if store.hosts === null}
		<p class="text-sm text-muted-foreground">
			{store.failed ? 'The worktrees could not be loaded.' : 'Loading…'}
		</p>
	{:else if !machines.length}
		<p class="text-sm text-muted-foreground">No machine has reported its worktrees.</p>
	{:else}
		<div class="grid grid-cols-1 gap-3 xl:grid-cols-2">
			{#each machines as m (m.host)}
				<section class="flex min-w-0 flex-col gap-2 rounded-lg border bg-card p-3">
					<header class="flex flex-wrap items-baseline gap-x-3 gap-y-1">
						<a class="font-semibold hover:underline" href="/machines/{encodeURIComponent(m.host)}"
							>{m.host}</a
						>
						{#if !m.connected}
							<span class="text-xs text-muted-foreground">offline, as of {fmtStamp(m.at)}</span>
						{/if}
						<span class="text-sm text-muted-foreground">
							{plural(m.copies.length, 'worktree')}{m.work ? ` · ${m.work} with work` : ''}{m.bytes
								? ` · ${fmtBytes(m.bytes)}`
								: ''}
						</span>
						{#if m.sync}
							<span class="ml-auto flex flex-wrap gap-x-3 text-xs text-muted-foreground">
								<span>{m.sync.inStep} of {m.sync.units} in step</span>
								{#if m.sync.moving}<span class="text-[var(--working)]">{m.sync.moving} moving</span
									>{/if}
								{#if m.sync.conflicts}
									<span class="text-destructive">{plural(m.sync.conflicts, 'conflict')}</span>
								{/if}
								{#if m.sync.kept}<span>{m.sync.kept} kept after removal</span>{/if}
							</span>
						{/if}
					</header>
					{#if !m.copies.length}
						<p class="text-sm text-muted-foreground">No worktree on this machine.</p>
					{:else}
						<ul class="flex min-w-0 flex-col text-sm">
							{#each m.copies as c (c.path)}
								{@const s = standing(c)}
								{@const chip = chipOf[`${c.host}:${c.path}`]}
								<li
									class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 border-t py-1 first:border-t-0"
								>
									<FolderGitIcon
										class="size-3.5 shrink-0 text-muted-foreground"
										aria-hidden="true"
									/>
									<a
										class="min-w-0 truncate font-medium hover:underline"
										href={worktreeHref(c)}
										title={c.path}>{c.name}</a
									>
									<span class="truncate text-xs text-muted-foreground"
										>{c.workspace}/{c.project ?? '.'}</span
									>
									<span class="ml-auto flex shrink-0 items-center gap-2">
										{#if chip}
											<span
												class="inline-flex items-center gap-1 text-xs text-muted-foreground"
												title={chip.title}
											>
												<i
													class={cn(
														'inline-block size-1.5 rounded-full',
														chip.dot,
														chip.busy && 'animate-pulse'
													)}
													aria-hidden="true"
												></i>
												{chip.label}
											</span>
										{/if}
										<Badge variant={s.tone}>{s.text}</Badge>
										<span class="w-16 text-right text-xs text-muted-foreground tabular-nums"
											>{c.missing || !c.changed_at
												? '—'
												: fmtDuration(Math.max(0, live.now - c.changed_at))}</span
										>
										<span class="w-14 text-right text-xs text-muted-foreground tabular-nums"
											>{c.size !== null ? fmtBytes(c.size) : '—'}</span
										>
									</span>
								</li>
							{/each}
						</ul>
					{/if}
				</section>
			{/each}
		</div>
		{#if sync.view && units.length}
			<UnitTable
				{units}
				hosts={sync.view.hosts.filter((h) => h.status && (!host || h.host === host))}
			/>
		{/if}
	{/if}
</div>
