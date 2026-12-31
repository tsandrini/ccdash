<script lang="ts">
	// A session's head in one line: whose turn it is, its title (a click
	// renames it), where it runs, how full its context is, what can be done.
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import SearchIcon from '@lucide/svelte/icons/text-search';
	import PanelRightIcon from '@lucide/svelte/icons/panel-right';
	import type { Session } from '#lib/api/types.js';
	import SessionActions from '#lib/components/app/SessionActions.svelte';
	import SlidersIcon from '@lucide/svelte/icons/sliders-horizontal';
	import { ACTIONS } from '#lib/actions.js';
	import type { Menu } from '#lib/menu.js';
	import { pageMenu } from '#lib/page-menu.js';
	import { topbar } from '#lib/topbar.svelte.js';
	import InBar from '#lib/components/shell/InBar.svelte';
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { find } from '#lib/find.svelte.js';
	import { fmtDuration, fmtUsd, known, place } from '#lib/format.js';
	import { layout } from '#lib/layout.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { sessionItems, sessionMenu } from '#lib/session-menu.js';
	import { label, shown } from '#lib/session.js';
	import { shell } from '#lib/shell.svelte.js';
	import { dock } from '#lib/dock.svelte.js';
	import { pane } from '#lib/pane.svelte.js';
	import type { Copy } from '#lib/worktrees.js';

	let {
		session: s,
		worktrees,
		onrename
	}: { session: Session; worktrees: Copy[]; onrename: () => void } = $props();

	const turn = $derived(
		s.activity === 'permission'
			? 'permission'
			: shown(s) === 'your_turn'
				? 'your_turn'
				: s.activity === 'working'
					? 'working'
					: 'rest'
	);
	const says = $derived(
		{
			permission: 'Asks you',
			your_turn: 'Your turn',
			working: 'Working',
			rest: s.activity === 'gone' ? 'Ended' : 'Open'
		}[turn]
	);
	const where = $derived(
		[s.project ?? place(s.cwd), live.multiHost ? s.host : null].filter(Boolean).join(' · ')
	);
	const pct = $derived(known(s.context_pct) ? Math.round(s.context_pct) : null);
	const has = (piece: string) => !layout.now.bare.includes(piece);
	const href = $derived(`/sessions/${s.id}`);
	const menu = (): Menu =>
		pageMenu(
			label(s),
			[
				...sessionItems(s, ['continue']).slice(0, 1),
				[{ id: 'layout', label: 'Layout…', icon: SlidersIcon, run: () => (layout.open = true) }],
				...sessionItems(s, ['continue']).slice(1)
			],
			href
		);
	$effect.pre(() => topbar.offer(menu));
	const R = 6;
	const ring = 2 * Math.PI * R;
	const facts = $derived(
		[
			s.model,
			s.effort && `${s.effort} effort`,
			pct !== null && `context ${pct}% full`,
			s.cost_usd && fmtUsd(s.cost_usd),
			s.branch && `branch ${s.branch}`,
			s.cwd,
			s.claim && `claims: ${s.claim.what}`
		]
			.filter(Boolean)
			.join('\n')
	);
</script>

<div
	class="flex min-h-8 min-w-0 flex-1 items-center gap-2"
	data-testid="head-line"
	{@attach contextMenu(() => sessionMenu(s))}
>
	<span
		class="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground"
		title="{says} for {fmtDuration(Math.max(0, live.now - s.activity_since))}"
	>
		<Mark {turn} running={s.activity !== 'gone' && !s.asleep} />
		{#if has('time')}<span class="hidden tabular-nums @4xl/head:inline"
				>{says} {fmtDuration(Math.max(0, live.now - s.activity_since))}</span
			>{/if}
	</span>
	<h2 class="min-w-0 shrink truncate text-sm font-semibold">
		<button
			type="button"
			class="max-w-full truncate rounded px-1 hover:bg-foreground/[0.06]"
			title={s.activity === 'gone' ? label(s) : `${label(s)}\nClick to rename`}
			disabled={s.activity === 'gone'}
			onclick={onrename}>{label(s)}</button
		>
	</h2>
	{#if has('where')}<span
			class="hidden min-w-0 shrink-[2] truncate text-xs text-muted-foreground @2xl/head:block"
			title={facts}>{where}</span
		>{/if}
	{#each has('worktrees') ? worktrees.slice(0, 2) : [] as w (w.path)}
		<button
			type="button"
			class="hidden min-w-0 shrink-[3] items-center gap-1 rounded-full border px-2 py-0.5 text-xs text-muted-foreground hover:bg-accent/40 hover:text-foreground @3xl/head:inline-flex"
			title="{w.path}: {w.changed + w.untracked} changed"
			onclick={() => pane.show(s.id, 'changes', w.path)}
			><FolderGitIcon class="size-3 shrink-0" /><span class="truncate">{w.name}</span
			>{#if w.changed + w.untracked}<span class="tabular-nums">{w.changed + w.untracked}</span
				>{/if}</button
		>
	{/each}
	<span class="ml-auto flex shrink-0 items-center gap-1">
		{#if has('model') && s.model}<span
				class="mr-1 hidden text-xs text-muted-foreground @4xl/head:inline"
				title={facts}>{s.model}{s.effort ? ` · ${s.effort}` : ''}</span
			>{/if}
		{#if has('cost') && s.cost_usd}<span
				class="mr-1 hidden text-xs text-muted-foreground tabular-nums @3xl/head:inline"
				title={facts}>{fmtUsd(s.cost_usd)}</span
			>{/if}
		{#if pct !== null && has('context')}
			<span
				class="mr-1 inline-flex items-center gap-1 text-xs text-muted-foreground tabular-nums"
				title={facts}
			>
				<svg
					viewBox="0 0 16 16"
					class="size-4 -rotate-90"
					fill="none"
					stroke-width="2.5"
					aria-hidden="true"
				>
					<circle cx="8" cy="8" r={R} class="stroke-foreground/12" />
					<circle
						cx="8"
						cy="8"
						r={R}
						class={pct >= 90 ? 'stroke-critical' : pct >= 75 ? 'stroke-warning' : 'stroke-working'}
						stroke-dasharray="{(ring * pct) / 100} {ring}"
					/>
				</svg>
				<span class="hidden @3xl/head:inline">{pct}%</span>
			</span>
		{/if}
		{#if layout.now.find !== 'classic'}
			<Button
				variant="ghost"
				size="icon-sm"
				aria-label="Find in this session (Ctrl F)"
				title="Find in this session (Ctrl F)"
				onclick={() => find.show()}><SearchIcon /></Button
			>
		{/if}
		{#if turn === 'your_turn' && !shell.phone}
			<SessionActions session={s} pin={['resolve']} omit={ACTIONS.map((a) => a.id)} />
		{/if}
	</span>
</div>
{#if layout.now.dock !== 'classic' && shell.aside === 'over'}
	<InBar place="end">
		<Button
			variant="ghost"
			size="icon-sm"
			aria-label="Show the dock"
			onclick={() => (dock.open = !dock.open)}><PanelRightIcon /></Button
		>
	</InBar>
{/if}
