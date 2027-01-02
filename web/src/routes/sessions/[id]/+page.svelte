<script lang="ts">
	// The session page: header (title with inline rename, state, where and
	// branch, context, cost, Open in Claude, Open on and Wrap up with the
	// other actions in a menu), Chat / Shell / Details, the open asks pinned
	// above the composer; an ended session (also one only history still
	// knows) offers Resume. A session that continues another as a copy, or
	// was continued as one, links to it; its chat starts with the earlier
	// session's part. The worktrees it works in are listed in the header and
	// open in the side pane: a second column next to the chat, a sheet over
	// it on a narrow screen. A subagent it is looked into is there too, or has
	// the page (`&whole`) with the chat kept behind it.
	import { onDestroy, tick, untrack } from 'svelte';
	import { provideMedia } from '#lib/media.svelte.js';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import ArrowDownIcon from '@lucide/svelte/icons/arrow-down';
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import PanelRightIcon from '@lucide/svelte/icons/panel-right';
	import SlidersIcon from '@lucide/svelte/icons/sliders-horizontal';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import { resolvedNote } from '#lib/actions.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { renameSession } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import * as Tabs from '#lib/components/ui/tabs/index.js';
	import AskCard from '#lib/components/app/AskCard.svelte';
	import ProposalCard from '#lib/components/harness/ProposalCard.svelte';
	import { proposals } from '#lib/proposals.svelte.js';
	import Clock from '#lib/components/app/Clock.svelte';
	import Meter from '#lib/components/app/Meter.svelte';
	import SessionActions from '#lib/components/app/SessionActions.svelte';
	import StateBadge from '#lib/components/app/StateBadge.svelte';
	import Where from '#lib/components/app/Where.svelte';
	import AgentHead from '#lib/components/session/AgentHead.svelte';
	import AgentRunView from '#lib/components/session/AgentRunView.svelte';
	import ChatTab from '#lib/components/session/ChatTab.svelte';
	import Composer from '#lib/components/session/Composer.svelte';
	import DetailsTab from '#lib/components/session/DetailsTab.svelte';
	import ShellTab from '#lib/components/session/ShellTab.svelte';
	import SidePane from '#lib/components/session/SidePane.svelte';
	import { Convo, openConvo } from '#lib/components/session/convo.svelte.js';
	import { look, named, useRun } from '#lib/agent-run.svelte.js';
	import { fmtStamp, fmtUsd, known } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { pane } from '#lib/pane.svelte.js';
	import { providePromptFiles } from '#lib/prompt-files.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import { provideRunner } from '#lib/run.svelte.js';
	import {
		claimPaths,
		isAgent,
		label,
		linkName,
		movingNote,
		signature,
		shown
	} from '#lib/session.js';
	import { keepChat, lastChat } from '#lib/last-chat.js';
	import { monitor } from '#lib/monitor.svelte.js';
	import { resumableSession, starter } from '#lib/starter.svelte.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { sessionWorktrees, standing } from '#lib/worktrees.js';
	import type { Session } from '#lib/api/types.js';
	import FindBar from '#lib/components/session/FindBar.svelte';
	import HeadLine from '#lib/components/session/HeadLine.svelte';
	import LayoutPanel from '#lib/components/session/LayoutPanel.svelte';
	import Minimap from '#lib/components/session/Minimap.svelte';
	import PromptMarks from '#lib/components/session/PromptMarks.svelte';
	import Dock from '#lib/components/session/dock/Dock.svelte';
	import { find } from '#lib/find.svelte.js';
	import { layout } from '#lib/layout.svelte.js';
	import { arriving } from '#lib/motion.svelte.js';
	import { dock, type Kind } from '#lib/dock.svelte.js';
	import { topbar } from '#lib/topbar.svelte.js';

	const id = $derived(page.params.id!);
	providePromptFiles();
	// NOTE: here, not in the chat: the dock shows the same pictures
	const media = provideMedia();
	onDestroy(() => media.destroy());
	let convo = $state<Convo>(new Convo(''));
	const session = $derived(
		live.sessions.get(id) ??
			[...live.sessions.values()].find((s) => s.id.startsWith(id)) ??
			(convo.session?.id.startsWith(id) ? convo.session : undefined)
	);
	/** What this session proposed that waits to be published or rejected. */
	const proposed = $derived(proposals.of(session?.id ?? id));
	const hasDock = $derived(layout.now.dock !== 'classic');
	const wide = $derived(
		{ normal: 'max-w-3xl', wide: 'max-w-5xl', full: 'max-w-none' }[layout.now.width]
	);
	/** Air beside the chat, more where there is more room; a phone has none to give. */
	const AIR = 'px-3 sm:px-[clamp(1rem,6%,4rem)]';
	/** Room for the minimap beside the text (in px). */
	const MAP_FROM = 600;
	let chatRoom = $state(0);
	const tab = $derived(hasDock ? 'chat' : (page.url.searchParams.get('tab') ?? 'chat'));

	const mapped = $derived(
		layout.now.minimap === 'chat' && !shell.phone && tab === 'chat' && chatRoom >= MAP_FROM
	);
	/** The chat and what stands under it keep to the same edges, clear of the minimap. */
	const air = $derived(mapped ? 'pl-[clamp(1rem,6%,4rem)] pr-[max(6%,6.5rem)]' : AIR);
	let scroller = $state<HTMLDivElement | null>(null);
	let atEnd = $state(true);
	/** Growth this soon after a click or a key is what the user unfolded. */
	const OWN_DOING_MS = 700;
	let content = $state<HTMLDivElement | null>(null);
	let lastTop = 0;
	/** The heights of the chat and of what shows of it, at the last scroll. */
	let lastSize = [0, 0];
	let touchedAt = -Infinity;
	let editing = $state(false);
	let title = $state('');
	let renameError = $state('');

	// A new session: a new conversation, loaded from the start.
	$effect(() => {
		const current = id;
		untrack(() => {
			const opened = openConvo(current);
			convo = opened.convo;
			arriving(opened.here);
			atEnd = true;
		});
	});

	// "Sessions" leads back here, as long as the hub has it.
	const gone = $derived(!session && live.ready && convo.missing);
	$effect(() => {
		if (session) {
			const { id, workspace, host } = session;
			keepChat({ id, workspace, host });
		} else if (gone && lastChat()?.id === id) keepChat(null);
	});

	// Live changes to the session refetch the newest exchanges.
	$effect(() => {
		const sig = session ? signature(session) : '';
		void sig;
		untrack(() => {
			if (session && convo.loaded) convo.scheduleRefresh();
		});
	});

	// Keep the end in view while the user is there; what loads above keeps the place itself (`Earlier`).
	$effect(() => {
		const change = convo.changed;
		untrack(async () => {
			if (!scroller || !change.n || tab === 'details') return;
			await tick();
			if (change.mode === 'initial' || atEnd) scrollToEnd();
		});
	});

	// The composer growing, the window resizing and a picture that arrives
	// keep the end in view too; what the user unfolds stays where it is.
	$effect(() => {
		const [el, inner] = [scroller, content];
		if (!el || !inner) return;
		const observer = new ResizeObserver((entries) => {
			// NOTE: hidden behind a subagent it has no height, and would count as at the end
			if (!el.clientHeight) return;
			const own = performance.now() - touchedAt < OWN_DOING_MS;
			if (own && entries.every((e) => e.target === inner)) atEnd = near();
			else if (atEnd && tab !== 'details') scrollToEnd();
		});
		observer.observe(el);
		observer.observe(inner);
		return () => observer.disconnect();
	});

	function near(): boolean {
		return !scroller || scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
	}

	function onscroll() {
		if (!scroller?.clientHeight) return;
		const { scrollTop, scrollHeight, clientHeight } = scroller;
		// NOTE: only a move up leaves the end: content that grew meanwhile does not, nor
		// does the browser's own, when the chat gets shorter or has less room
		const squeezed = scrollHeight < lastSize[0] || clientHeight !== lastSize[1];
		if (near()) atEnd = true;
		else if (scrollTop < lastTop && !squeezed) atEnd = false;
		lastTop = scrollTop;
		lastSize = [scrollHeight, clientHeight];
	}

	/** Notes that what grows next is the user's own doing. */
	const touched = () => (touchedAt = performance.now());

	function scrollToEnd() {
		if (scroller) scroller.scrollTop = scroller.scrollHeight;
		atEnd = true;
	}

	function setTab(value: string) {
		const url = new URL(page.url.href);
		if (value === 'chat') url.searchParams.delete('tab');
		else url.searchParams.set('tab', value);
		// NOTE: through the router: `page.url` does not follow the browser's own `history.replaceState`
		goto(url, { replace: true, reset: false });
		if (value !== 'details') requestAnimationFrame(scrollToEnd);
	}

	async function saveTitle() {
		if (!session) return;
		try {
			live.put((await renameSession(session.id, title)).session);
			editing = false;
			renameError = '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else renameError = (e as Error).message;
		}
	}

	const moving = $derived(session ? movingNote(session) : null);
	const parent = $derived(session?.parent ? live.sessions.get(session.parent) : undefined);

	// Run on a shell code block of this page: its commands wait in the
	// pane's Terminal tab, for a shell on the session's machine.
	const runner = provideRunner(
		() => {
			if (session) pane.show(session.id, 'terminal');
		},
		() => Boolean(session && live.features(session.host).terminal)
	);
	$effect(() => {
		void id;
		untrack(() => runner.queue.clear());
	});

	// A link to something said here (`?at=`): the chat goes there, once.
	$effect(() => {
		const at = Number(page.url.searchParams.get('at'));
		if (!at || !convo.loaded || convo.session?.id !== session?.id) return;
		const here = convo;
		untrack(async () => {
			dock.wide = false;
			goto(page.url.pathname, { replace: true, reset: false });
			// NOTE: after the chat went to its end
			await tick();
			await new Promise(requestAnimationFrame);
			atEnd = false;
			await find.to(here, at);
		});
	});

	/** The subagent that has the page; the chat stays as it is behind it. */
	const large = $derived(named().whole ? named().agent : null);
	const seen = useRun(
		() => session,
		() => large
	);
	// Large and back: the focus goes along, and the chat is where it was.
	let was: string | null | undefined;
	let region = $state<HTMLDivElement | null>(null);
	$effect(() => {
		const now = large;
		untrack(async () => {
			const [before, top] = [was, lastTop];
			was = now;
			if (before === undefined || now === before) return;
			await tick();
			// NOTE: Firefox forgets where a hidden element was scrolled to
			if (!now && scroller && !atEnd) scroller.scrollTop = top;
			const at = document.activeElement;
			const lost = !at || at === document.body || at.matches(':disabled') || !at.checkVisibility();
			if (lost) (now ? region : scroller)?.focus();
		});
	});
	$effect(() => {
		const { agent, whole } = named();
		if (!session || !agent || whole) return;
		const of = session.id;
		untrack(() => {
			pane.show(of, 'agents', agent);
			// NOTE: the pane remembers it from here on, and closes
			goto(page.url.pathname, { replace: true, reset: false });
		});
	});

	/** The review has the page where the dock is a sheet over it. */
	const reviewing = $derived(hasDock && shell.phone && dock.wide && dock.pinned === 'changes');
	/** The dock has the page: the chat stays as it is behind it. */
	const behind = $derived(
		hasDock &&
			dock.wide &&
			(shell.dock === 'over' ? dock.drawn : dock.open === true) &&
			!large &&
			!shell.phone
	);

	// A window turned on its side, or the sessions back beside the chat, may put
	// the dock over the chat: not before it is asked for.
	const fits = $derived(`${monitor.key} ${shell.dock === shell.places.dock}`);
	let stood = untrack(() => fits);
	$effect(() => {
		if (stood === fits) return;
		stood = fits;
		untrack(() => (dock.drawn = false));
	});

	/** Classic's pane has no window of its own. */
	const aside = $derived(
		shell.dock !== 'float' ? shell.dock : shell.notThere('right') ? 'over' : 'right'
	);

	const store = useWorktrees();
	const worktrees = $derived(session ? sessionWorktrees(session, store.copies) : []);
	const side = $derived(session ? pane.of(session.id) : null);

	const noted = (s: Session) =>
		isAgent(s) ||
		s.continues ||
		s.continued_as ||
		moving ||
		s.asleep ||
		resolvedNote(s) ||
		s.waiting_for?.startsWith('error:');
	function startRename() {
		if (!session) return;
		title = label(session);
		editing = true;
	}
	$effect(() => {
		if (layout.now.head !== 'bar' || !session) return;
		topbar.content = inBar;
		return () => (topbar.content = null);
	});
	$effect(() => {
		if (!hasDock) return;
		pane.instead = (tab) => dock.show(tab as Kind);
		return () => (pane.instead = null);
	});
	// NOTE: before the page is drawn, or the last session's module is for a moment
	$effect.pre(() => {
		const now = id;
		untrack(() => {
			dock.enter(now, {
				over: shell.dock === 'over',
				asks: Boolean(session?.asks.length)
			});
			find.close();
			find.text = '';
		});
	});
</script>

<svelte:window
	onkeydown={(e) => {
		// NOTE: a review that has the page finds in its changes
		if (e.defaultPrevented) return;
		if (e.key === 'f' && (e.ctrlKey || e.metaKey) && !e.shiftKey && layout.now.find !== 'classic') {
			// NOTE: a second Ctrl F is the browser's own
			if ((e.target as HTMLElement | null)?.closest?.('[data-testid=find], .xterm')) return;
			e.preventDefault();
			find.show();
			return;
		}
		if (e.key === 'Escape' && behind && !e.defaultPrevented && !shell.peek && !layout.open) {
			// NOTE: in a terminal and in a field it is theirs
			if ((e.target as HTMLElement | null)?.closest?.('.xterm, input, textarea')) return;
			// NOTE: or the dock takes it as well, where it lies over the chat
			e.preventDefault();
			dock.wide = false;
			return;
		}
		if (e.key !== 'Escape' || !large || !session || e.defaultPrevented || shell.peek) return;
		// NOTE: Escape in a field is the field's
		if ((e.target as HTMLElement | null)?.closest?.('input, textarea, select')) return;
		look(session.id, null);
	}}
/>

<svelte:head>
	<title>{session ? label(session) : 'Session'} · ccdash</title>
</svelte:head>

{#snippet rename()}
	<form
		class="flex items-center gap-2"
		onsubmit={(e) => {
			e.preventDefault();
			saveTitle();
		}}
	>
		<Input bind:value={title} maxlength={100} aria-label="Session title" class="h-8" autofocus />
		<Button type="submit" size="sm" needs="sessions:manage">Save</Button>
		<Button type="button" variant="ghost" size="sm" onclick={() => (editing = false)}>Cancel</Button
		>
	</form>
	{#if renameError}<p class="text-xs text-critical" role="alert">{renameError}</p>{/if}
{/snippet}

{#snippet notes(s: Session)}
	{#if isAgent(s)}
		<p class="text-xs text-muted-foreground">
			{#if parent}Started by <a class="underline" href="/sessions/{parent.id}">{label(parent)}</a
				>{:else}Started by session {s.parent?.slice(0, 8)}{/if}
		</p>
	{/if}
	{#if s.continues}
		<p class="text-xs text-muted-foreground">
			Continues <a class="underline" href="/sessions/{s.continues}"
				>{linkName(s, live.sessions.get(s.continues), s.continues)}</a
			> as a copy: the chat starts with that session's part.
		</p>
	{/if}
	{#if s.continued_as}
		<p class="text-xs text-muted-foreground">
			Continued as <a class="underline" href="/sessions/{s.continued_as}"
				>{linkName(s, live.sessions.get(s.continued_as), s.continued_as)}</a
			>, a copy: the conversation goes on there.
		</p>
	{/if}
	{#if moving}
		<p
			class="flex items-center gap-1.5 text-xs font-medium text-working"
			role="status"
			data-testid="moving"
		>
			<LoaderCircleIcon class="size-3.5 animate-spin" aria-hidden="true" />
			{moving}
		</p>
	{:else if s.asleep}
		<p class="text-xs text-muted-foreground">
			Asleep: Claude Code stopped its idle process. A message restarts it from its saved
			conversation.
		</p>
	{/if}
	{#if resolvedNote(s)}
		<p class="text-xs font-medium text-your-turn">{resolvedNote(s)}</p>
	{/if}
	{#if s.waiting_for?.startsWith('error:')}
		<p class="font-mono text-xs text-critical" role="alert">{s.waiting_for}</p>
	{/if}
	{#if s.claim && s.activity !== 'gone' && layout.now.head === 'classic'}
		<p class="truncate text-xs" title={claimPaths(s).join(', ')}>
			<span class="font-medium text-muted-foreground">Claims</span>
			{s.claim.what}{claimPaths(s).length ? ` · ${claimPaths(s).join(', ')}` : ''}
		</p>
	{/if}
{/snippet}

{#snippet inBar()}
	{#if session}<HeadLine {session} {worktrees} onrename={startRename} />{/if}
{/snippet}

{#if !session}
	<div class="p-6 text-center text-sm text-muted-foreground">
		{#if convo.missing || live.ready}
			No session {id.slice(0, 8)} is known to the hub (it may have ended before the hub restarted).
			<a class="underline" href="/sessions">All sessions</a>
		{:else}
			Loading…
		{/if}
	</div>
{:else}
	{@const s = session}
	<div
		class="relative flex h-full min-w-0 {(hasDock ? shell.bar : aside) === 'bottom'
			? 'flex-col'
			: ''}"
		data-dock-page
	>
		<div class="min-h-0 min-w-0 flex-1 flex-col {behind ? 'hidden' : 'flex'}">
			{#if large}
				<header class="border-t-2 border-b border-t-task/60 bg-muted/40 px-3 py-2 sm:px-4">
					<AgentHead session={s} agent={large} {seen} whole />
				</header>
				<div
					bind:this={region}
					tabindex="-1"
					class="min-h-0 flex-1 overflow-y-auto px-3 py-3 outline-none sm:px-4"
					data-testid="agent-page"
				>
					<div class="mx-auto max-w-3xl">
						{#key large}<AgentRunView session={s} agent={large} {seen} />{/key}
					</div>
				</div>
				<footer class="border-t bg-muted/40 px-3 py-2 sm:px-4">
					<div class="mx-auto flex max-w-3xl items-center gap-3">
						{#if s.asks.length}
							<p class="text-xs font-medium text-permission">
								Claude waits for your answer in the chat.
							</p>
						{:else}
							<p class="text-xs text-muted-foreground">
								Claude talks to this agent; you talk to the session.
							</p>
						{/if}
						<Button
							size="sm"
							variant={s.asks.length ? 'default' : 'outline'}
							class="ml-auto"
							onclick={() => look(s.id, null)}>Back to the chat</Button
						>
					</div>
				</footer>
			{/if}
			<div class={large ? 'hidden' : 'contents'}>
				{#if layout.now.head !== 'classic'}
					{#if layout.now.head === 'line'}
						<header class="@container/head flex border-b px-2 py-1 sm:px-3">
							{@render inBar()}
						</header>
					{/if}
					<div
						class="flex flex-col gap-1 border-b px-3 py-1.5 sm:px-4 {editing || noted(s)
							? ''
							: 'hidden'}"
					>
						{#if editing}{@render rename()}{/if}{@render notes(s)}
					</div>
				{:else}
					<header class="flex flex-col gap-1.5 border-b px-3 py-2 sm:px-4">
						<div class="flex flex-wrap items-center gap-x-2 gap-y-1">
							<StateBadge activity={shown(s)} />
							<Clock since={s.activity_since} class="text-xs" />
							{#if s.renaming}<span class="text-xs text-muted-foreground"
									>renamed; adopted at the next prompt</span
								>{/if}
							<span class="ml-auto flex items-center gap-2">
								{#if known(s.context_pct)}
									<span class="inline-flex items-center gap-1.5 text-xs text-muted-foreground"
										><Meter pct={s.context_pct} label="context" />
										{Math.round(s.context_pct)}%</span
									>
								{/if}
								{#if known(s.lines_added) || known(s.lines_removed)}
									<span
										class="text-xs text-muted-foreground tabular-nums"
										title="Lines added and removed"
										>+{s.lines_added ?? 0} −{s.lines_removed ?? 0}</span
									>
								{/if}
								{#if s.cost_usd}<span class="text-xs text-muted-foreground"
										>{fmtUsd(s.cost_usd)}</span
									>{/if}
								{#if s.remote_url}
									<Button
										variant="outline"
										size="xs"
										href={s.remote_url}
										target="_blank"
										rel="noopener noreferrer"
									>
										Open in Claude <ExternalLinkIcon />
									</Button>
								{/if}
							</span>
						</div>
						{#if editing}
							{@render rename()}
						{:else}
							<div class="flex min-w-0 items-center gap-2">
								<h2 class="flex min-w-0 items-center gap-1 text-base font-semibold">
									<span class="truncate">{label(s)}</span>
									{#if s.activity !== 'gone'}
										<Button
											variant="ghost"
											size="icon-xs"
											aria-label="Rename session"
											title="Rename"
											needs="sessions:manage"
											onclick={() => {
												title = label(s);
												editing = true;
											}}><PencilIcon /></Button
										>
									{/if}
								</h2>
								<div class="ml-auto flex shrink-0 flex-col items-end gap-1">
									<SessionActions
										session={s}
										pin={['open', 'resolve']}
										omit={['rename', 'continue']}
										labelled
										page
									/>
									{#if hasDock && shell.phone}
										<Button
											variant="outline"
											size="xs"
											aria-label="Show the dock"
											onclick={() => (dock.open = !dock.drawn)}><PanelRightIcon /> Dock</Button
										>
									{/if}
								</div>
							</div>
						{/if}
						<Where session={s} workspace />
						{#if worktrees.length}
							<div
								class="flex min-w-0 flex-wrap items-center gap-1 text-xs"
								data-testid="session-worktrees"
							>
								<span class="font-medium text-muted-foreground">Worktrees</span>
								{#each worktrees as w (w.path)}
									{@const stand = standing(w)}
									<button
										type="button"
										class="inline-flex max-w-full items-center gap-1 rounded-full border px-2 py-0.5 hover:bg-accent/40 {side?.open &&
										side.target === w.path
											? 'bg-sidebar-accent'
											: ''}"
										title="{w.path}: {stand.text}"
										onclick={() => pane.show(s.id, 'changes', w.path)}
									>
										<FolderGitIcon
											class="size-3 shrink-0 text-muted-foreground"
											aria-hidden="true"
										/>
										<span class="truncate"
											>{w.project && w.project !== s.project ? `${w.project} · ` : ''}{w.name}</span
										>
										{#if stand.tone !== 'secondary'}
											<span class="shrink-0 text-muted-foreground">{stand.text}</span>
										{/if}
									</button>
								{/each}
							</div>
						{/if}
						{@render notes(s)}
					</header>
				{/if}
				<Tabs.Root value={tab} onValueChange={setTab} class="min-h-0 flex-1 gap-0">
					<div class="mx-3 mt-2 flex items-center gap-2 sm:mx-4 {hasDock ? 'hidden' : ''}">
						<Tabs.List class="w-fit">
							<Tabs.Trigger value="chat">Chat</Tabs.Trigger>
							<Tabs.Trigger value="shell">Shell</Tabs.Trigger>
							<Tabs.Trigger value="details">Details</Tabs.Trigger>
						</Tabs.List>
						{#if !hasDock}
							<Button
								variant={layout.open ? 'secondary' : 'ghost'}
								size="sm"
								class="ml-auto"
								aria-label="Layout"
								aria-expanded={layout.open}
								title="How this page is laid out"
								data-testid="layout-button"
								onclick={() => (layout.open = !layout.open)}
							>
								<SlidersIcon />
								<span class="hidden sm:inline">Layout</span>
							</Button>
						{/if}
						<Button
							variant={side?.open ? 'secondary' : 'ghost'}
							size="sm"
							aria-label={side?.open ? 'Close the side pane' : 'Open the side pane'}
							aria-pressed={side?.open ?? false}
							title="What this session changes, and a shell on its machine, next to the chat"
							data-testid="pane-toggle"
							onclick={() => pane.toggle(s.id)}
						>
							<PanelRightIcon />
							<span class="hidden sm:inline">Side pane</span>
						</Button>
					</div>
					<div class="relative flex min-h-0 flex-1 flex-col" bind:clientWidth={chatRoom}>
						{#if find.open && layout.now.find !== 'classic'}<FindBar {convo} />{/if}
						{#if mapped}<Minimap {convo} {scroller} {content} />
						{:else if layout.now.minimap === 'prompts' && !shell.phone && tab === 'chat'}<PromptMarks
								{convo}
								{scroller}
							/>{/if}
						<div
							bind:this={scroller}
							data-chat-scroller
							{onscroll}
							tabindex="-1"
							class="relative min-h-0 flex-1 overflow-y-auto {air} py-3 outline-none"
						>
							<div
								bind:this={content}
								class="mx-auto {wide}"
								data-density={layout.now.density}
								onclickcapture={touched}
								onkeydowncapture={touched}
							>
								<Tabs.Content value="chat"><ChatTab {convo} session={s} /></Tabs.Content>
								<Tabs.Content value="shell"><ShellTab {convo} /></Tabs.Content>
								<Tabs.Content value="details"
									>{#if tab === 'details'}<DetailsTab session={s} {convo} />{/if}</Tabs.Content
								>
							</div>
						</div>
					</div>
					{#if !atEnd && tab !== 'details'}
						<div class="pointer-events-none relative">
							<Button
								variant="secondary"
								size="sm"
								class="pointer-events-auto absolute -top-12 right-4 shadow"
								onclick={scrollToEnd}
							>
								<ArrowDownIcon /> Latest
							</Button>
						</div>
					{/if}
				</Tabs.Root>
				{#if proposed.length && !s.asks.length && tab === 'chat'}
					<div class="bg-background pb-2 {air}">
						<div class="mx-auto w-full {wide}" data-testid="session-proposal">
							{#key `${proposed[0].entry.id}/${proposed[0].draft.version}`}
								<ProposalCard waiting={proposed[0]} count={proposed.length} />
							{/key}
						</div>
					</div>
				{/if}
				{#if s.activity === 'gone'}
					<footer class="border-t bg-background py-2 {air}">
						<div class="mx-auto flex w-full {wide} flex-wrap items-center gap-2">
							<p class="text-xs text-muted-foreground">
								Ended {fmtStamp(s.activity_since)}.{s.continued_as
									? ' The conversation goes on in a copy; resuming this one starts another.'
									: s.workspace
										? ` Resume it in the background, on ${s.host} or another machine.`
										: ' It ran outside every workspace, so it cannot be resumed from here.'}
							</p>
							<span class="ml-auto flex items-center gap-2">
								{#if s.workspace}
									<Button
										size="sm"
										variant={s.continued_as ? 'outline' : 'default'}
										needs="sessions:launch"
										onclick={() => starter.show({ resume: resumableSession(s) })}>Resume…</Button
									>
								{/if}
								{#if s.continued_as}
									<Button size="sm" href="/sessions/{s.continued_as}">Open the copy</Button>
								{/if}
							</span>
						</div>
					</footer>
				{:else if s.asks.length || (s.hooked && !isAgent(s)) || s.channel || s.asleep}
					<footer class="flex flex-col gap-2 border-t bg-background py-2 {air}">
						<div class="mx-auto flex w-full {wide} flex-col gap-2">
							{#if s.asks.length}
								{#key s.asks[0].id}
									<AskCard session={s.id} ask={s.asks[0]} count={s.asks.length} />
								{/key}
							{/if}
							{#if (s.hooked && !isAgent(s)) || s.channel || s.asleep}
								<!-- NOTE: its text and its files are one session's -->
								{#key s.id}
									<Composer
										session={s}
										onsent={(kind) => {
											if (kind === 'message') convo.scheduleRefresh();
											requestAnimationFrame(scrollToEnd);
										}}
									/>
								{/key}
							{/if}
						</div>
					</footer>
				{/if}
			</div>
		</div>
		{#if hasDock && !large && !shell.phone}
			<Dock session={s} {convo} {worktrees} />
		{:else if !hasDock && side?.open && !large && aside !== 'over'}
			<SidePane
				session={s}
				{aside}
				class={aside === 'bottom'
					? 'h-[42%] shrink-0 border-t'
					: 'w-[46%] max-w-3xl shrink-0 border-l'}
			/>
		{/if}
	</div>
	<LayoutPanel beside={hasDock && !shell.phone && shell.bar === 'right'} />
	{#if shell.phone || (!hasDock && aside === 'over')}
		<Sheet.Root
			open={((hasDock ? dock.drawn : side?.open) && !large) ?? false}
			onOpenChange={(open) => {
				if (open) return;
				if (hasDock) dock.open = false;
				else pane.close(s.id);
			}}
		>
			<Sheet.Content
				side="right"
				class="gap-0 p-0 data-[side=right]:w-full {reviewing
					? 'data-[side=right]:sm:max-w-none'
					: 'data-[side=right]:sm:max-w-xl'}"
				showCloseButton={false}
				onCloseAutoFocus={(event) => {
					if (!large) return;
					event.preventDefault();
					region?.focus();
				}}
				onEscapeKeydown={(event) => {
					// NOTE: Esc in the pane's terminal is the shell's (an editor's, a pager's)
					if ((event.target as HTMLElement | null)?.closest?.('.xterm')) event.preventDefault();
				}}
			>
				<Sheet.Header class="sr-only p-0">
					<Sheet.Title>Side pane</Sheet.Title>
					<Sheet.Description
						>What this session changes, its agents, and a shell on its machine</Sheet.Description
					>
				</Sheet.Header>
				{#if hasDock}<Dock session={s} {convo} {worktrees} sheet />
				{:else}<SidePane session={s} />{/if}
			</Sheet.Content>
		</Sheet.Root>
	{/if}
{/if}
