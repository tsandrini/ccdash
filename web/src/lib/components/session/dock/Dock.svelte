<script lang="ts">
	// The Dock beside the chat. "Follow": one module at a time, the one the
	// work is about now, until you pick another; never while the pointer is on
	// it. "Stack": everything relevant as cards, the first one open. It stands
	// where you put it in windows of this shape (`shell.dock`). At an edge of
	// the page its buttons are that edge, and it opens out of them; over the
	// chat and floating they are in it, and one button in the bar above the
	// page shows it. The element stays the same one in every place, so a shell
	// in it runs on.
	import { onDestroy, tick, untrack } from 'svelte';
	import { fade } from 'svelte/transition';
	import { motion } from '#lib/motion.svelte.js';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import LocateFixedIcon from '@lucide/svelte/icons/locate-fixed';
	import SlidersIcon from '@lucide/svelte/icons/sliders-horizontal';
	import PanelRightIcon from '@lucide/svelte/icons/panel-right';
	import XIcon from '@lucide/svelte/icons/x';
	import MaximizeIcon from '@lucide/svelte/icons/maximize-2';
	import MinimizeIcon from '@lucide/svelte/icons/minimize-2';
	import type { Session } from '#lib/api/types.js';
	import ResizeHandle from '#lib/components/app/ResizeHandle.svelte';
	import InBar from '#lib/components/shell/InBar.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { find } from '#lib/find.svelte.js';
	import { blocksOf, handed } from '#lib/handed.svelte.js';
	import { AIR, DockMove } from '#lib/dock-move.svelte.js';
	import { layout } from '#lib/layout.svelte.js';
	import { LEAST, type Edges } from '#lib/places.js';
	import { shell } from '#lib/shell.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { under } from '#lib/side-rows.js';
	import { files } from '#lib/session-files.svelte.js';
	import { OPENS_AT, modules, dock, inPlace, type Kind, type Module } from '#lib/dock.svelte.js';
	import { cn } from '#lib/utils.js';
	import { access } from '#lib/access.svelte.js';
	import { worktrees as store } from '#lib/worktrees.svelte.js';
	import type { Copy } from '#lib/worktrees.js';
	import type { Convo } from '../convo.svelte.js';
	import DockModule from './DockModule.svelte';
	import PlaceMenu from './PlaceMenu.svelte';

	let {
		session: s,
		convo,
		worktrees,
		sheet = false
	}: {
		session: Session;
		convo: Convo;
		worktrees: Copy[];
		/** It is in a sheet over the page (a phone). */
		sheet?: boolean;
	} = $props();
	let el = $state<HTMLElement>();
	const named = $derived(layout.now.names === 'names');
	const mover = new DockMove(() => el);
	const place = $derived(mover.now ? 'float' : shell.dock);
	/** Its buttons are in it, not at an edge of the page. */
	const loose = $derived(sheet || place === 'float' || place === 'over');
	/** They lie in a row, below it. */
	const flat = $derived(!loose && place === 'bottom');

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
			// NOTE: what hides the chat comes only when asked for
			(shell.dock === 'over'
				? dock.drawn
				: shell.dock === 'float'
					? dock.open === true
					: (dock.open ??
						(layout.now.opens === 'itself' && ready && (all[0]?.weight ?? 0) >= OPENS_AT)))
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

	function close() {
		dock.open = false;
		dock.wide = false;
		dock.step = null;
	}
	/** The focus is in it. */
	let inside = $state(false);
	/** A keyboard on the screen leaves room for what is written in alone. */
	const away = $derived(shell.typing && !inside && !sheet && place !== 'right');
	const floats = $derived(!sheet && !wide && place === 'float');
	const drawer = $derived(!sheet && !wide && place === 'over');
	/** Where a floating one is: to the same corner in a window of any size. */
	const spot = $derived.by(() => {
		if (!floats) return '';
		const { x, y, w, h } = mover.now?.box ?? shell.places.box;
		const width = `clamp(${LEAST.w}rem, ${w}rem, 100% - ${2 * AIR}rem)`;
		const height = `clamp(${LEAST.h}rem, ${h}rem, 100% - ${2 * AIR}rem)`;
		const at = (size: string, part: number) =>
			`calc(${AIR}rem + (100% - ${2 * AIR}rem - ${size}) * ${part})`;
		return [
			`--dock-w: ${width}`,
			`--dock-h: ${height}`,
			`--dock-x: ${at(width, x)}`,
			`--dock-y: ${at(height, y)}`
		].join('; ');
	});
	const head = {
		onpointerdown: (e: PointerEvent) => !sheet && !dock.wide && mover.down(e),
		onpointermove: (e: PointerEvent) => mover.move(e),
		onpointerup: () => mover.drop(),
		onpointercancel: () => mover.cancel()
	};
	const grip = $derived(
		cn(
			'flex items-center gap-2 border-b py-1.5 pr-1.5 pl-3',
			!sheet && !wide && 'touch-none select-none',
			!sheet && !wide && (mover.now ? 'cursor-grabbing' : 'cursor-grab')
		)
	);
	const EDGES: [Edges, string][] = [
		['n', 'inset-x-2 -top-1 h-2 cursor-ns-resize'],
		['s', 'inset-x-2 -bottom-1 h-2 cursor-ns-resize'],
		['w', 'inset-y-2 -left-1 w-2 cursor-ew-resize'],
		['e', 'inset-y-2 -right-1 w-2 cursor-ew-resize'],
		['nw', '-top-1.5 -left-1.5 size-4 cursor-nwse-resize pointer-coarse:size-7'],
		['ne', '-top-1.5 -right-1.5 size-4 cursor-nesw-resize pointer-coarse:size-7'],
		['sw', '-bottom-1.5 -left-1.5 size-4 cursor-nesw-resize pointer-coarse:size-7'],
		['se', '-right-1.5 -bottom-1.5 size-4 cursor-nwse-resize pointer-coarse:size-7']
	];

	function pick(k: Kind) {
		if (open && !stacked && kind === k && !loose && !dock.wide) dock.open = false;
		else {
			if (k !== 'step') dock.step = null;
			dock.show(k);
		}
	}
</script>

<svelte:window
	onkeydowncapture={(e) => {
		if (e.key !== 'Escape' || !mover.cancel()) return;
		e.preventDefault();
		e.stopPropagation();
	}}
	onkeydown={(e) => {
		if (e.key !== 'Escape' || !drawer || !open || e.defaultPrevented || shell.peek) return;
		// NOTE: in a terminal and in a field it is theirs
		if ((e.target as HTMLElement | null)?.closest?.('.xterm, input, textarea')) return;
		e.preventDefault();
		close();
	}}
/>

{#snippet side()}
	{#if open && now}
		<aside
			bind:this={el}
			style={spot}
			class={cn(
				'relative flex min-w-0 bg-background',
				!sheet && !mover.now && (place === 'right' || drawer ? 'soft-side' : 'soft-in'),
				sheet && 'h-full flex-1',
				wide && 'h-auto min-h-0 flex-1',
				wide || sheet
					? ''
					: place === 'bottom'
						? 'h-[42%] shrink-0'
						: place === 'right'
							? `h-full w-[22.5rem] shrink-0 border-l ${named ? 'max-w-[calc(100%-27.5rem)]' : 'max-w-[calc(100%-25.5rem)]'}`
							: floats
								? 'absolute top-(--dock-y) left-(--dock-x) z-20 h-(--dock-h) w-(--dock-w) rounded-xl border shadow-2xl'
								: 'absolute inset-y-0 right-0 z-20 w-[25rem] max-w-[calc(100%-4rem)] border-l shadow-xl',
				mover.now && 'opacity-90',
				away && 'hidden'
			)}
			data-place={sheet ? 'sheet' : place}
			data-testid="dock"
			data-kind={now.kind}
			aria-label="Dock"
			onpointerenter={() => (over = true)}
			onpointerleave={() => (over = false)}
			onfocusin={() => (inside = true)}
			onfocusout={() => (inside = false)}
		>
			<div class="flex min-w-0 flex-1 flex-col">
				{#if stacked}
					<header class={grip} {...head}>
						<h2 class="shrink-0 text-sm font-semibold">Dock</h2>
						<span class="min-w-0 truncate text-xs text-muted-foreground"
							>what matters most on top</span
						>
						<span class="ml-auto flex shrink-0 items-center gap-0.5">
							{#if !sheet}<PlaceMenu />{/if}
							<Button variant="ghost" size="icon-xs" aria-label="Close the dock" onclick={close}
								><XIcon /></Button
							>
						</span>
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
										class="shrink-0 {x.weight >= OPENS_AT
											? 'font-medium'
											: 'text-muted-foreground'}">{x.title}</span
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
					<header class={grip} {...head}>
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
								<span
									class="min-w-0 truncate px-1.5 text-xs text-muted-foreground/70"
									title={now.why}>{now.now ? now.why : ''}</span
								>
							{/if}
							{#if !sheet && !wide}<PlaceMenu />{/if}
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
							<Button variant="ghost" size="icon-xs" aria-label="Close the dock" onclick={close}
								><XIcon /></Button
							>
						</span>
					</header>
					{#each staying as k (k)}
						<div
							class="soft-in min-h-0 flex-1 overflow-y-auto p-3 {now.kind === k ? '' : 'hidden'}"
						>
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
			</div>
			{#if loose}{@render strip()}{/if}
			<!-- NOTE: it measures the column against the page's row, so the column has to be -->
			<!-- in that row itself. What the row keeps is the chat and the strip -->
			{#if wide || sheet}
				<!-- NOTE: nothing to drag it against -->
			{:else if floats}
				{#each EDGES as [edges, at] (edges)}
					<div
						class="absolute z-10 touch-none select-none {at}"
						role="presentation"
						data-edge={edges}
						onpointerdown={(e) => mover.down(e, edges)}
						onpointermove={(e) => mover.move(e)}
						onpointerup={() => mover.drop()}
						onpointercancel={() => mover.cancel()}
					></div>
				{/each}
			{:else if place === 'bottom'}
				{#key shell.shape}<ResizeHandle
						name={shell.sized('session-dock-under')}
						label="The dock"
						edge="top"
						min={10}
						keep={22.5}
					/>{/key}
			{:else}
				{#key `${shell.shape} ${place}`}<ResizeHandle
						name={shell.sized(drawer ? 'session-dock-over' : 'session-dock')}
						label="The dock"
						edge="left"
						min={18}
						keep={drawer ? 4 : named ? 27.5 : 25.5}
					/>{/key}
			{/if}
		</aside>
	{/if}
{/snippet}

{#snippet badge(x: Module, at: string)}
	<span
		class="absolute {at} h-3.5 min-w-3.5 rounded-full px-0.5 text-center text-[0.6rem] leading-[0.875rem] font-medium tabular-nums {x.weight >=
		60
			? 'bg-working text-white'
			: 'bg-foreground/15'}">{x.count ? Math.min(99, x.count) : ''}</span
	>
{/snippet}

{#snippet strip()}
	<nav
		class="shrink-0 items-center gap-0.5 bg-sidebar {flat
			? 'h-10 overflow-x-auto border-t px-2'
			: `${named ? 'w-[4.5rem] px-1' : 'w-10'} flex-col overflow-y-auto border-l py-1.5`} {floats
			? 'rounded-r-xl'
			: ''} {shell.typing && flat ? 'hidden' : 'flex'}"
		aria-label="Modules of the dock"
		data-testid="dock-bar"
	>
		{#each inPlace(all) as group, g (g)}
			{#if g && group.length}<hr
					class="shrink-0 {flat ? 'mx-1 h-5 w-px bg-border' : 'my-1 w-5'}"
				/>{/if}
			{#each group as x (x.kind)}
				<button
					type="button"
					class={cn(
						'relative flex shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-foreground/[0.07] hover:text-foreground',
						named
							? flat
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
						class={cn(
							'size-4',
							x.kind === 'files' && files.playing && 'animate-pulse text-working'
						)}
					/>
					{#if named}<span class="max-w-full truncate">{NAMES[x.kind]}</span>{/if}
					{#if x.count}{@render badge(
							x,
							named && !flat ? 'top-0.5 right-2' : '-top-0.5 -right-0.5'
						)}{/if}
				</button>
			{/each}
		{/each}
		<button
			type="button"
			class="flex size-8 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-foreground/[0.07] hover:text-foreground {flat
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
	{@render side()}
{:else}
	{#if loose && !mover.now}
		{@const top = all[0]}
		<InBar place="end">
			<Button
				variant={open ? 'secondary' : 'ghost'}
				size="icon-sm"
				class="relative"
				aria-label={open ? 'Close the dock' : 'Show the dock'}
				aria-pressed={open}
				title={open
					? 'Close the dock'
					: ['Show the dock', top && [top.title, top.now].filter(Boolean).join(': ')]
							.filter(Boolean)
							.join('\n')}
				data-testid="dock-button"
				onclick={() => (open ? close() : (dock.open = true))}
			>
				<PanelRightIcon />
				{#if !open && top?.weight >= OPENS_AT}{@render badge(top, '-top-0.5 -right-0.5')}{/if}
			</Button>
		</InBar>
	{/if}
	{#if drawer && open}
		<button
			type="button"
			class="absolute inset-0 z-10 bg-black/20"
			aria-label="Close the dock"
			tabindex="-1"
			onclick={close}
			transition:fade={{ duration: motion.fade(120) }}
		></button>
	{/if}
	{#if mover.now?.edge}
		<!-- NOTE: where it goes when it is let go -->
		<div
			class="pointer-events-none absolute z-10 rounded-lg border-2 border-dashed border-working bg-working/10 {mover
				.now.edge === 'right'
				? 'inset-y-1 right-1 w-[22.5rem] max-w-[50%]'
				: 'inset-x-1 bottom-1 h-[42%]'}"
			data-testid="dock-target"
		></div>
	{/if}
	{@render side()}{#if !loose}{@render strip()}{/if}
{/if}
