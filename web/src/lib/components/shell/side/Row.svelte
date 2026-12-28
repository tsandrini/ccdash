<script lang="ts">
	// A session in the pane. One with weight is written strong and has room
	// for what it does; one at rest is a single quiet line. A right click, or
	// the "…" that takes the place of the time under the pointer, has what
	// can be done to it.
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import EyeOffIcon from '@lucide/svelte/icons/eye-off';
	import { page } from '$app/state';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import { contextMenu, menus } from '#lib/context-menu.svelte.js';
	import { meterLevel } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { folded, hasWords } from '#lib/match.js';
	import { PAST } from '#lib/past.js';
	import { rowMenu } from '#lib/session-menu.js';
	import { active, ago, type Kid, type SideRow } from '#lib/side-list.js';
	import { side } from '#lib/side.svelte.js';
	import { cn } from '#lib/utils.js';
	import { shared } from '#lib/settings.svelte.js';
	import Kids from './Kids.svelte';
	import Mark from './Mark.svelte';
	import Said, { type Find } from './Said.svelte';
	import Squares from './Squares.svelte';

	let {
		row,
		where = false,
		find
	}: {
		row: SideRow;
		/** Name its project: the list is not laid out by them. */
		where?: boolean;
		find: Find;
	} = $props();

	const here = $derived(
		page.url.pathname === `/sessions/${row.id}` ||
			(page.url.pathname === PAST && page.url.searchParams.get('id') === row.id)
	);
	const strong = $derived(active(row));
	const two = $derived(strong && side.lines === 2 && Boolean(row.line || where));
	const place = $derived(
		row.project ?? (row.workspace ? live.wsName(row.workspace) : 'outside the workspaces')
	);
	const away = $derived(Boolean(live.here && row.host !== live.here && live.multiHost));
	const hit = (k: Kid) =>
		find.words.length > 0 && (find.said.has(k.id) || hasWords(folded(k.title), find.words));
	const under = $derived(
		row.kids.filter((k) => hit(k) || (strong && (side.lines === 2 || k.turn === 'permission')))
	);
	/** Its squares were opened. */
	let open = $state(false);
	const drawn = $derived(shared.get<'auto' | 'squares' | 'names'>('agents.pane'));
	const squares = $derived(
		strong &&
			side.lines === 2 &&
			row.kids.length > 0 &&
			!find.words.length &&
			!(drawn === 'names' || (drawn === 'auto' && here))
	);
	const named = $derived(
		squares && !open
			? under.filter((k) => k.turn === 'permission').map((k) => ({ ...k, depth: 0 }))
			: under
	);
	const going = $derived(row.kids.filter((k) => k.turn !== 'rest').length);
	const METER = {
		normal: 'bg-sidebar-foreground/35',
		warning: 'bg-warning',
		critical: 'bg-critical'
	};
</script>

<div class="group/row relative" {@attach contextMenu(() => rowMenu(row))}>
	<a
		href={row.href}
		aria-current={here ? 'page' : undefined}
		title="{row.title}{row.line ? `\n${row.line}` : ''}\n{place} on {row.host}"
		class={cn(
			'flex gap-2 rounded-md px-2.5 group-hover/row:bg-sidebar-foreground/5 group-data-menu-open/row:bg-sidebar-foreground/8 pointer-coarse:py-2',
			two ? 'py-1.5' : strong ? 'py-1' : 'py-[3px]',
			here && 'bg-sidebar-foreground/8 group-hover/row:bg-sidebar-foreground/8'
		)}
		data-testid="side-row"
		data-turn={row.turn}
		data-running={row.running}
	>
		<span class="flex h-5 shrink-0 items-center"
			><Mark turn={row.turn} running={row.running} /></span
		>
		<span class="min-w-0 flex-1">
			<span class="flex h-5 items-center gap-2 text-sm">
				<span
					class={cn(
						'min-w-0 flex-1 truncate',
						strong || here ? 'text-sidebar-foreground' : 'text-sidebar-foreground/65',
						(row.turn === 'permission' || row.turn === 'your_turn') && 'font-medium'
					)}><Highlight text={row.title} words={find.words} /></span
				>
				{#if row.private}
					<EyeOffIcon class="size-3 shrink-0 text-muted-foreground" aria-label="Private chat" />
				{/if}
				{#if side.lines === 1 && going}
					<span class="shrink-0 text-xs text-working tabular-nums" title="{going} at work under it"
						>+{going}</span
					>
				{/if}
				{#if !two && where}
					<span class="max-w-[38%] shrink-0 truncate text-xs text-muted-foreground"
						><Highlight text={place} words={find.words} /></span
					>
				{/if}
				<span
					class="shrink-0 text-xs text-muted-foreground tabular-nums pointer-fine:group-hover/row:invisible pointer-fine:group-has-focus-visible/row:invisible pointer-fine:group-data-menu-open/row:invisible"
					>{ago(live.now - (strong ? row.since : row.touched))}</span
				>
			</span>
			{#if two}
				<span class="flex items-center gap-2 text-xs leading-4 text-muted-foreground">
					{#if where}<span
							class="max-w-[45%] shrink-0 truncate font-medium text-sidebar-foreground/70"
							><Highlight text={place} words={find.words} /></span
						>{/if}
					<span
						class={cn('min-w-0 flex-1 truncate', row.turn === 'permission' && 'text-permission')}
						>{row.line}</span
					>
					{#if away}<span class="shrink-0">{row.host}</span>{/if}
					{#if row.ctx !== null}
						<span
							class="relative h-1 w-6 shrink-0 overflow-hidden rounded-full bg-sidebar-foreground/10"
							title="Context {Math.round(row.ctx)} % full"
							><i
								class="absolute inset-y-0 left-0 rounded-full {METER[meterLevel(row.ctx)]}"
								style="width:{Math.min(100, Math.max(8, row.ctx))}%"
							></i></span
						>
					{/if}
				</span>
			{/if}
			<Said {find} id={row.id} title={row.title} />
		</span>
	</a>
	<button
		type="button"
		class={cn(
			'absolute right-1.5 flex size-6 items-center justify-center rounded-md text-muted-foreground opacity-0 group-hover/row:opacity-100 group-has-focus-visible/row:opacity-100 group-data-menu-open/row:opacity-100 hover:bg-sidebar-foreground/10 hover:text-sidebar-foreground pointer-coarse:hidden',
			two ? 'top-1' : strong ? 'top-0.5' : 'top-px'
		)}
		aria-label="What can be done with {row.title}"
		aria-haspopup="menu"
		data-testid="side-more"
		onclick={(e) => menus.under(e.currentTarget, rowMenu(row), e.currentTarget.parentElement!)}
	>
		<EllipsisIcon class="size-4" />
	</button>
</div>
{#if squares}<Squares kids={row.kids} {open} toggle={() => (open = !open)} />{/if}
{#if named.length}<Kids kids={named} {find} {hit} full={squares && open} />{/if}
