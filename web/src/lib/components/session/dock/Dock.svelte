<script lang="ts">
	// The Dock beside the chat. "Follow": one module at a time, the one the
	// work is about now, until you pick another; never while the pointer is on
	// it. "Stack": everything relevant as cards, the first one open. Its bar
	// at the edge stays when it is closed.
	import { onDestroy, tick, untrack } from 'svelte';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import LocateFixedIcon from '@lucide/svelte/icons/locate-fixed';
	import SlidersIcon from '@lucide/svelte/icons/sliders-horizontal';
	import XIcon from '@lucide/svelte/icons/x';
	import MaximizeIcon from '@lucide/svelte/icons/maximize-2';
	import MinimizeIcon from '@lucide/svelte/icons/minimize-2';
	import type { Session } from '#lib/api/types.js';
	import ResizeHandle from '#lib/components/app/ResizeHandle.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { find } from '#lib/find.svelte.js';
	import { blocksOf, handed } from '#lib/handed.svelte.js';
	import { layout } from '#lib/layout.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { under } from '#lib/side-rows.js';
	import { files } from '#lib/session-files.svelte.js';
	import { OPENS_AT, modules, dock, type Kind } from '#lib/dock.svelte.js';
	import { cn } from '#lib/utils.js';
	import { access } from '#lib/access.svelte.js';
	import { worktrees as store } from '#lib/worktrees.svelte.js';
	import type { Copy } from '#lib/worktrees.js';
	import type { Convo } from '../convo.svelte.js';
	import DockModule from './DockModule.svelte';

	let {
		session: s,
		convo,
		worktrees,
		place
	}: {
		session: Session;
		convo: Convo;
		worktrees: Copy[];
		place: 'beside' | 'under' | 'over';
	} = $props();
	const sheet = $derived(place === 'over');
	const under_ = $derived(place === 'under');

	/** It changes by itself at most this often, and only for something clearly more relevant. */
	const CALM_MS = 8000;
	const CLEARLY = 12;

	const kids = $derived(under(s, live.list));
	const list = $derived(handed(s.id));
	/** The list as the terminal shows it, unless one line does. */
	const shownList = $derived(layout.now.commands === 'list' ? list : undefined);
	// NOTE: for a moment after a change of session the chat is still the last one's
	const loaded = $derived(convo.loaded && convo.session?.id === s.id);
	// The commands of the last answer, once it is whole.
	const answer = $derived.by(() => {
		if (s.activity === 'working' || s.activity === 'permission') return null;
		const reply = convo.exchanges.at(-1)?.items.findLast((i) => i.kind === 'reply');
		return reply?.kind === 'reply' ? reply : null;
	});
	const answered = $derived(answer && `${answer.id} ${answer.html.length}`);
	$effect(() => {
		if (!answered || !loaded) return;
		untrack(() => answer && list.take(String(answer.id), blocksOf(answer.html)));
	});
	$effect(() => {
		const mark = `${convo.changed.n > 0} ${shownFiles} ${convo.exchanges.at(-1)?.id}`;
		if (loaded) untrack(() => files.want(s.id, mark));
	});
	const shownFiles = $derived(
		convo.exchanges
			.slice(-3)
			.flatMap((e) => e.items)
			.reduce(
				(n, i) => n + (i.kind === 'shown' ? 1 : i.kind === 'tool' ? (i.pictures?.length ?? 0) : 0),
				0
			)
	);
	const every = $derived(
		modules(
			s,
			convo,
			kids,
			worktrees,
			{
				step: dock.step,
				find:
					layout.now.find === 'list' && find.open && find.text.trim().length > 1
						? find.hits(convo).length
						: null
			},
			live.now,
			live.connected(s.host) && live.features(s.host).terminal,
			shownList ?? null,
			files.session === s.id ? files.rows : []
		)
	);
	const isOff = (k: Kind) => layout.now.off.includes(k === 'commands' ? 'terminal' : k);
	/** One left out comes for as long as it is asked for: Run needs its terminal. */
	const all = $derived(every.filter((x) => !isOff(x.kind) || x.kind === dock.pinned));
	/** It has the page; where it is a sheet, it has that already. */
	const wide = $derived(dock.wide && !sheet);
	/** The review scrolls by itself, between its head and its foot. */
	const whole = (k: Kind) => k === 'changes' && layout.now.worktree === 'review';
	const NAMES: Record<Kind, string> = {
		step: 'Output',
		find: 'Found',
		commands: 'Commands',
		agents: 'Agents',
		running: 'Running',
		changes: 'Worktree',
		files: 'Files',
		tasks: 'Tasks',
		notes: 'Notes',
		terminal: 'Terminal',
		ran: 'It ran',
		about: 'About'
	};
	const stacked = $derived(layout.now.dock === 'stack');
	let auto = $state<Kind | null>(null);
	let since = 0;
	let over = $state(false);
	let cards = $state<Partial<Record<Kind, boolean>>>({});
	/** These go on out of view: a shell runs, a recording plays. */
	const STAY: Kind[] = ['terminal', 'files'];
	let visited = $state<Partial<Record<Kind, boolean>>>({});
	/** All that is weighed is here: what loads first must not win for it. */
	const ready = $derived(
		loaded && (store.hosts !== null || store.failed || !access.can('worktrees:read'))
	);
	// Another session starts over.
	let of = '';
	$effect.pre(() => {
		if (s.id === of) return;
		of = s.id;
		auto = null;
		since = 0;
		cards = {};
		visited = {};
	});
	$effect(() => {
		const top = all[0];
		if (!top || !ready) return;
		const at = all.find((x) => x.kind === auto);
		// NOTE: only something in use is worth holding on to
		const hold = at && at.weight >= OPENS_AT && (over || performance.now() - since < CALM_MS);
		if (at && (top.kind === auto || hold || top.weight < at.weight + CLEARLY)) {
			if (top.weight < 90 || top.kind === auto || at.weight >= 90) return;
		}
		auto = top.kind;
		since = performance.now();
	});
	const kind = $derived(
		dock.pinned && all.some((x) => x.kind === dock.pinned) ? dock.pinned : auto
	);
	const now = $derived(all.find((x) => x.kind === kind) ?? all[0]);
	const open = $derived(
		sheet ||
			(dock.open ?? (layout.now.opens === 'itself' && ready && (all[0]?.weight ?? 0) >= OPENS_AT))
	);
	$effect(() => {
		if (!open) return;
		const k = now?.kind;
		if (k && STAY.includes(k) && !stacked) visited[k] = true;
	});
	const staying = $derived(STAY.filter((k) => visited[k] && all.some((x) => x.kind === k)));
	$effect(() => {
		// NOTE: closed under the pointer, it is not told that the pointer left
		if (!open) over = false;
	});
	const cardOpen = (k: Kind, i: number) => cards[k] ?? (dock.pinned ? dock.pinned === k : i === 0);

	/** The kinds in view, as one text: it changes only when they do. */
	const inView = $derived(
		!open
			? ''
			: stacked
				? all
						.filter((x, i) => cardOpen(x.kind, i))
						.map((x) => x.kind)
						.join(' ')
				: (now?.kind ?? '')
	);
	$effect(() => {
		dock.shown = inView ? (inView.split(' ') as Kind[]) : [];
	});
	onDestroy(() => {
		dock.shown = [];
	});

	// Asked for from the strip, the chat or the review: its card opens and comes into view.
	$effect(() => {
		const k = dock.asked && untrack(() => dock.pinned);
		if (!k || !stacked) return;
		untrack(() => (cards = { ...cards, [k]: true }));
		void tick().then(() =>
			document.getElementById(`card-${k}`)?.scrollIntoView({ block: 'nearest' })
		);
	});

	function pick(k: Kind) {
		if (open && !stacked && kind === k && !sheet && !dock.wide) dock.open = false;
		else {
			if (k !== 'step') dock.step = null;
			dock.show(k);
		}
	}
</script>

{#snippet side()}
	{#if open && now}
		<aside
			class={cn(
				'relative flex min-w-0 flex-col bg-background',
				!sheet && (under_ ? 'soft-in' : 'soft-side'),
				wide && 'h-full! w-auto! max-w-none! flex-1! border-l-0',
				under_
					? 'h-[42%] shrink-0'
					: sheet
						? 'h-full flex-1'
						: `h-full w-[22.5rem] shrink-0 border-l ${layout.now.names === 'names' ? 'max-w-[calc(100%-28.5rem)]' : 'max-w-[calc(100%-26.5rem)]'}`
			)}
			data-testid="dock"
			data-kind={now.kind}
			aria-label="Dock"
			onpointerenter={() => (over = true)}
			onpointerleave={() => (over = false)}
		>
			{#if stacked}
				<header class="flex items-center gap-2 border-b py-1.5 pr-1.5 pl-3">
					<h2 class="shrink-0 text-sm font-semibold">Dock</h2>
					<span class="min-w-0 truncate text-xs text-muted-foreground"
						>what matters most on top</span
					>
					<Button
						variant="ghost"
						size="icon-xs"
						class="ml-auto"
						aria-label="Close the dock"
						onclick={() => {
							dock.open = false;
							dock.wide = false;
							dock.step = null;
						}}><XIcon /></Button
					>
				</header>
				<div class="min-h-0 flex-1 overflow-y-auto p-2">
					{#each all as x, i (x.kind)}
						{@const on = cardOpen(x.kind, i)}
						<section
							id="card-{x.kind}"
							class="mb-1.5 rounded-lg border {on ? 'bg-background' : 'bg-muted/30'}"
						>
							<button
								type="button"
								class="flex w-full min-w-0 items-center gap-2 px-3 py-2 text-left text-sm"
								aria-expanded={on}
								title={x.why}
								onclick={() => (cards = { ...cards, [x.kind]: !on })}
							>
								<x.icon
									class="size-4 shrink-0 {x.weight >= OPENS_AT
										? 'text-foreground'
										: 'text-muted-foreground'}"
								/>
								<span
									class="shrink-0 {x.weight >= OPENS_AT ? 'font-medium' : 'text-muted-foreground'}"
									>{x.title}</span
								>
								<span class="min-w-0 truncate text-xs text-muted-foreground tabular-nums"
									>{x.now}</span
								>
								<ChevronDownIcon
									class="ml-auto size-4 shrink-0 text-muted-foreground transition-transform {on
										? ''
										: '-rotate-90'}"
								/>
							</button>
							{#if on}<div
									class="soft-in border-t {whole(x.kind)
										? 'flex h-[60vh] flex-col'
										: `overflow-y-auto p-3 ${x.kind === 'terminal' ? 'h-[60vh]' : 'max-h-[60vh]'}`}"
								>
									<DockModule kind={x.kind} session={s} {convo} {kids} list={shownList} />
								</div>{/if}
						</section>
					{/each}
				</div>
			{:else}
				<header class="flex items-center gap-2 border-b py-1.5 pr-1.5 pl-3">
					<now.icon class="size-4 shrink-0" />
					<h2 class="shrink-0 text-sm font-semibold">{now.title}</h2>
					<span
						class="truncate text-xs text-muted-foreground tabular-nums {now.now && !dock.pinned
							? 'max-w-[60%] shrink-0'
							: 'min-w-0'}">{whole(now.kind) ? '' : now.now || now.why}</span
					>
					<!-- NOTE: the words give way, never the buttons -->
					<span
						class="ml-auto flex items-center gap-0.5 *:data-[slot=button]:shrink-0 {dock.pinned
							? 'shrink-0'
							: 'min-w-0'}"
					>
						{#if dock.pinned}
							<Button
								variant="ghost"
								size="xs"
								title="You picked this. Let it follow the work again"
								onclick={() => {
									auto = null;
									dock.follow();
								}}><LocateFixedIcon /> Follow</Button
							>
						{:else}
							<span class="min-w-0 truncate px-1.5 text-xs text-muted-foreground/70" title={now.why}
								>{now.now ? now.why : ''}</span
							>
						{/if}
						{#if !sheet}<Button
								variant="ghost"
								size="icon-xs"
								aria-label={wide ? 'Back beside the chat' : 'Large: the whole page'}
								aria-pressed={wide}
								title={wide ? 'Back beside the chat (esc)' : 'Large: the whole page'}
								data-testid="dock-wide"
								onclick={() => {
									if (!wide) dock.show(now.kind);
									dock.wide = !wide;
								}}
								>{#if wide}<MinimizeIcon />{:else}<MaximizeIcon />{/if}</Button
							>{/if}
						<Button
							variant="ghost"
							size="icon-xs"
							aria-label="Close the dock"
							onclick={() => {
								dock.open = false;
								dock.wide = false;
								dock.step = null;
							}}><XIcon /></Button
						>
					</span>
				</header>
				{#each staying as k (k)}
					<div class="soft-in min-h-0 flex-1 overflow-y-auto p-3 {now.kind === k ? '' : 'hidden'}">
						<DockModule
							kind={k}
							session={s}
							{convo}
							{kids}
							list={shownList}
							active={now.kind === k}
						/>
					</div>
				{/each}
				{#if !staying.includes(now.kind)}
					{#key now.kind}
						<div
							class="soft-in min-h-0 flex-1 {whole(now.kind)
								? 'flex flex-col'
								: 'overflow-y-auto p-3'}"
						>
							<DockModule kind={now.kind} session={s} {convo} {kids} list={shownList} />
						</div>
					{/key}
				{/if}
			{/if}
			{#if wide && s.asks.length}
				<footer
					class="flex items-center gap-3 border-t bg-muted/40 px-3 py-2"
					data-testid="dock-asks"
				>
					<p class="text-xs font-medium text-permission">
						Claude waits for your answer in the chat.
					</p>
					<Button size="sm" class="ml-auto" onclick={() => (dock.wide = false)}
						>Back to the chat</Button
					>
				</footer>
			{/if}
			<!-- NOTE: it measures the column against the page's row, so the column has to be -->
			<!-- in that row itself. What the row keeps is the chat and the strip -->
			{#if wide}
				<!-- NOTE: nothing to drag it against -->
			{:else if place === 'beside'}
				<ResizeHandle
					name="session-dock"
					label="The dock"
					edge="left"
					min={18}
					keep={layout.now.names === 'names' ? 28.5 : 26.5}
				/>
			{:else if under_}
				<ResizeHandle name="session-dock-under" label="The dock" edge="top" min={10} keep={22.5} />
			{/if}
		</aside>
	{/if}
{/snippet}

{#snippet strip()}
	{@const named = layout.now.names === 'names'}
	<nav
		class="flex shrink-0 items-center gap-0.5 bg-sidebar/60 {under_
			? 'h-10 overflow-x-auto border-t px-2'
			: `${named ? 'w-[4.5rem] px-1' : 'w-10'} flex-col overflow-y-auto border-l py-1.5`}"
		aria-label="Modules of the dock"
		data-testid="dock-bar"
	>
		{#each all.toSorted( (a, b) => (a.weight >= 20 === b.weight >= 20 ? 0 : a.weight >= 20 ? -1 : 1) ) as x, i (x.kind)}
			{#if i > 0 && x.weight < 20 && all.filter((y) => y.weight >= 20).length === i}<hr
					class={under_ ? 'mx-1 h-5 w-px bg-border' : 'my-1 w-5'}
				/>{/if}
			<button
				type="button"
				class={cn(
					'relative flex shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-foreground/[0.07] hover:text-foreground',
					named
						? under_
							? 'h-8 gap-1.5 px-2 text-xs'
							: 'w-full flex-col gap-1 py-1.5 text-[10px] leading-none'
						: 'size-8',
					open && !stacked && kind === x.kind && 'bg-foreground/[0.09] text-foreground'
				)}
				aria-label={x.title}
				aria-pressed={open && kind === x.kind}
				title={[x.title, x.now, x.why].filter(Boolean).join('\n')}
				onclick={() => pick(x.kind)}
			>
				<x.icon
					class={cn('size-4', x.kind === 'files' && files.playing && 'animate-pulse text-working')}
				/>
				{#if named}<span class="max-w-full truncate">{NAMES[x.kind]}</span>{/if}
				{#if x.count}<span
						class="absolute {named && !under_
							? 'top-0.5 right-2'
							: '-top-0.5 -right-0.5'} min-w-3.5 rounded-full px-0.5 text-center text-[0.6rem] leading-[0.875rem] font-medium tabular-nums {x.weight >=
						60
							? 'bg-working text-white'
							: 'bg-foreground/15'}">{x.count > 99 ? '99' : x.count}</span
					>{/if}
			</button>
		{/each}
		<button
			type="button"
			class="flex size-8 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-foreground/[0.07] hover:text-foreground {under_
				? 'ml-auto'
				: 'mt-auto'}"
			aria-label="Layout"
			aria-expanded={layout.open}
			title="Layout: {layout.preset?.name ?? 'your mix'}"
			data-testid="layout-button"
			onclick={() => (layout.open = !layout.open)}><SlidersIcon class="size-4" /></button
		>
	</nav>
{/snippet}

{#if sheet}
	<div class="flex h-full min-w-0">{@render side()}{@render strip()}</div>
{:else if under_}
	{@render strip()}{@render side()}
{:else}
	{@render side()}{@render strip()}
{/if}
