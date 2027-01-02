<script lang="ts">
	// The shell: the rail of areas with its pane, on a phone a tab bar and
	// sheets (`lib/shell.svelte.ts`); the topbar with the scope, the range
	// where it applies, the connection state, the palette and the theme;
	// the live store and the worker start here. `#token=`, `#session=` and
	// `#pair` links from pairing and old notifications are honoured.
	import './layout.css';
	import { onMount, untrack } from 'svelte';
	import { browser, dev } from '$app/env';
	import { afterNavigate, goto, onNavigate } from '$app/navigation';
	import { page } from '$app/state';
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import PanelLeftIcon from '@lucide/svelte/icons/panel-left';
	import SearchIcon from '@lucide/svelte/icons/search';
	import { Button } from '#lib/components/ui/button/index.js';
	import { TooltipProvider } from '#lib/components/ui/tooltip/index.js';
	import ActivityBar from '#lib/components/app/ActivityBar.svelte';
	import CommandPalette from '#lib/components/app/CommandPalette.svelte';
	import ContextMenu from '#lib/components/app/ContextMenu.svelte';
	import ConnState from '#lib/components/app/ConnState.svelte';
	import HelpDialog from '#lib/components/app/HelpDialog.svelte';
	import LoginDialog from '#lib/components/app/LoginDialog.svelte';
	import NotePanel from '#lib/components/notes/NotePanel.svelte';
	import PrivateChip from '#lib/components/app/PrivateChip.svelte';
	import RangePicker from '#lib/components/app/RangePicker.svelte';
	import ScopeChip from '#lib/components/shell/ScopeChip.svelte';
	import { topbar } from '#lib/topbar.svelte.js';
	import ProjectDialog from '#lib/components/app/ProjectDialog.svelte';
	import RenameDialog from '#lib/components/app/RenameDialog.svelte';
	import SessionDialogs from '#lib/components/app/SessionDialogs.svelte';
	import StartSheet from '#lib/components/app/StartSheet.svelte';
	import Told from '#lib/components/app/Told.svelte';
	import EndShell from '#lib/components/terminal/EndShell.svelte';
	import WorkspaceDialogs from '#lib/components/workspaces/WorkspaceDialogs.svelte';
	import Actions from '#lib/components/shell/Actions.svelte';
	import PageBar from '#lib/components/shell/PageBar.svelte';
	import PaneButton from '#lib/components/shell/PaneButton.svelte';
	import Rail from '#lib/components/shell/Rail.svelte';
	import Strip from '#lib/components/shell/Strip.svelte';
	import ScopeSheet from '#lib/components/shell/ScopeSheet.svelte';
	import TabBar from '#lib/components/shell/TabBar.svelte';
	import { attention } from '#lib/attention.svelte.js';
	import { proposals } from '#lib/proposals.svelte.js';
	import { itemOf, viewOf } from '#lib/nav-views.js';
	import { rangeState } from '#lib/range.svelte.js';
	import { settingsSearch } from '#lib/settings-search.svelte.js';
	import { monitor } from '#lib/monitor.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import { menus } from '#lib/context-menu.svelte.js';
	import { motion, turnPage } from '#lib/motion.svelte.js';
	import { background, setToken, token } from '#lib/api/client.js';
	import { access } from '#lib/access.svelte.js';
	import { layout } from '#lib/layout.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { shared } from '#lib/settings.svelte.js';
	import { palette } from '#lib/palette.svelte.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import { pwa } from '#lib/pwa.svelte.js';
	import { areas } from '#lib/nav.js';
	import { scope } from '#lib/scope.svelte.js';
	import { wantsOwner } from '#lib/session.js';
	import { badge, TabTitle } from '#lib/tab-title.js';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();
	let mainEl = $state<HTMLElement | null>(null);

	/** The pattern behind the page, where Settings › Appearance has one. */
	const behind = $derived.by(() => {
		const pattern = shared.get<string>('appearance.background');
		const here =
			shared.get<string>('appearance.background_pages') === 'all' ||
			page.url.pathname.startsWith('/projects');
		return here && pattern !== 'none' ? pattern : undefined;
	});

	$effect.pre(() => {
		document.documentElement.dataset.motion = motion.level;
	});
	// One page fades into the next, once that one has its content.
	onNavigate(({ from, to, complete }) => {
		if (!from || from.url.pathname === to?.url?.pathname) return;
		return new Promise<void>((show) => {
			const turned = turnPage(() => {
				show();
				return complete;
			});
			if (!turned) show();
		});
	});

	// NOTE: SvelteKit resets the window's scroll; the page scrolls inside `main`
	afterNavigate(({ type, from, to }) => {
		shell.peek = false;
		// NOTE: its rows are about what the last page showed
		menus.open = false;
		const left = from?.url;
		if (!left || left.pathname === to?.url?.pathname) return;
		settingsSearch.query = '';
		// NOTE: what was settled there no longer wants anyone
		if (viewOf(left.pathname)?.id === 'system') background(() => attention.load());
		if (type === 'popstate') return;
		// NOTE: what the address points at brings itself into view
		if (!document.getElementById(to?.url?.hash.slice(1) ?? '')) mainEl?.scrollTo(0, 0);
		// NOTE: not on the way back to a session (popstate): the arrow would lead in a circle
		if (to?.route.id === '/sessions/[id]' && from?.route.id !== '/sessions/[id]')
			back = {
				href: left.pathname + left.search,
				label: areas.find((a) => a.match(left.pathname))?.label ?? 'the last page'
			};
	});
	$effect(() => {
		void shell.phone;
		void monitor.key;
		untrack(() => (shell.peek = false));
	});
	// NOTE: only a phone has that sheet: turned on its side, it may be none
	$effect(() => {
		if (page.state.more && !shell.phone) history.back();
	});

	/** Where ccdash's own things are: on a phone the bar has them. */
	const own = $derived(shell.phone ? 'classic' : layout.now.scope);
	const view = $derived(viewOf(page.url.pathname));
	const item = $derived(itemOf(view, page.url.pathname));
	const paneOpen = $derived(shell.docked || shell.peek);
	/** A session's page; not the list, and not the past ones. */
	const inSession = $derived(page.route.id === '/sessions/[id]');
	/** Where a phone's arrow leads from a session: the page before it. */
	let back = $state({ href: '/sessions', label: 'Sessions' });

	$effect(() => {
		// NOTE: `me` may come after the snapshot, and says what may be read
		if (!live.ready || !access.me) return;
		untrack(() => void attention.load());
		const timer = setInterval(() => background(() => attention.load()), 60_000);
		return () => clearInterval(timer);
	});

	$effect(() => {
		void live.harness;
		if (live.ready && access.me) untrack(() => void proposals.load());
	});

	// The tab and the installed app say the number the Sessions entry has.
	const waiting = $derived(live.list.filter((s) => scope.covers(s) && wantsOwner(s)).length);
	let tab = $state.raw<TabTitle | null>(null);
	$effect(() => {
		const mine = new TabTitle(dev ? __CCDASH_LIVE__ : '');
		tab = mine;
		return () => mine.stop();
	});
	$effect(() => {
		if (tab) tab.count = waiting;
		// NOTE: a phone stops the app once it is away, and the badge would stay as it was
		if (!shell.phone) badge(waiting);
	});

	const area = $derived(areas.find((a) => a.match(page.url.pathname)));
	const title = $derived(area?.label ?? 'ccdash');
	/** The hub is from before this page: no permission would help. */
	const older = $derived(live.hub && area?.since && live.hub.protocol < area.since);
	/** The permission this page reads with, when the hub said this token lacks it. */
	const unread = $derived(
		area?.needs && access.me && !access.can(area.needs) ? area.needs : undefined
	);

	/** What a link's hash asks: pairing (`#token=`), a notification's
	 * session (`#session=`), `#pair`. */
	function parseHash(hash: string) {
		const token = hash.match(/token=([^&]+)/)?.[1];
		const session = hash.match(/session=([^&]+)/)?.[1];
		const pair = /(^#|&)pair(&|$)/.test(hash);
		if (!token && !session && !pair) return null;
		return {
			token: token && decodeURIComponent(token),
			session: session && decodeURIComponent(session),
			pair
		};
	}

	/** Honours the link's hash and drops it from the address and the history. */
	async function takeHash() {
		const link = parseHash(location.hash);
		if (!link) return;
		const bare = location.pathname + location.search;
		// NOTE: at once, for the token; with the router's own state, without
		// which Back to this entry does nothing
		history.replaceState(history.state, '', bare);
		if (link.token) {
			setToken(link.token);
			live.run();
			pwa.syncSubscription();
		}
		// NOTE: the router has the address with the hash still and would write it
		// into later entries; and a link pasted over the open page is an entry it
		// does not know
		await goto(bare, { replace: true, reset: false }).catch(() => {});
		if (link.session) goto(`/sessions/${link.session}`);
		else if (link.pair) goto('/settings/devices');
	}

	// NOTE: before the pages mount: their first fetch must carry a pairing link's token
	if (browser) {
		const paired = parseHash(location.hash)?.token;
		if (paired) setToken(paired);
		// NOTE: and they wait for what the token may read (a dev server may hold a key instead)
		if (token() || dev) void access.load();
	}

	$effect(() => prefs.takePalettes(live.hosts));

	// The shared settings: read once the hub answers, again whenever it
	// says one changed (on another device, or here), and after the link to
	// it was away.
	$effect(() => {
		void live.settings;
		if (live.ready && live.conn.kind === 'live' && access.can('settings:read'))
			untrack(() => void shared.load());
	});
	$effect(() => {
		if (shared.unauthorized) live.needToken = true;
	});

	onMount(() => {
		// NOTE: every page sets its own title; the dev servers of `just live` are marked here, once
		prefs.applyTheme();
		matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => prefs.applyTheme());
		takeHash();
		addEventListener('hashchange', takeHash);
		live.start();
		pwa.start((id) => goto(`/sessions/${id}`));
	});
</script>

<svelte:head>
	<title>{title} · ccdash</title>
</svelte:head>

{#snippet ends()}
	{#each topbar.in('end') as part (part)}{@render part()}{/each}
{/snippet}

{#snippet everything()}
	<Button
		variant="ghost"
		size="icon-sm"
		class="shrink-0"
		aria-label="Search everything (Ctrl k)"
		title="Search everything (Ctrl k)"
		onclick={() => palette.show()}><SearchIcon /></Button
	>
{/snippet}

<TooltipProvider delayDuration={300}>
	<div class="flex h-full flex-col">
		{#if own === 'strip'}<Strip />{/if}
		<div class="relative flex min-h-0 flex-1">
			{#if !shell.phone}<Rail />{/if}
			<div class="flex h-full min-w-0 flex-1 flex-col" inert={shell.peek}>
				<header
					class="z-10 flex min-h-11 shrink-0 items-start gap-2 border-b bg-background/90 px-2 py-1.5 backdrop-blur max-sm:items-center sm:px-3"
				>
					{#if shell.phone && inSession}
						<Button variant="ghost" size="icon" href={back.href} aria-label="Back to {back.label}">
							<ArrowLeftIcon />
						</Button>
					{:else if own === 'side'}
						<!-- NOTE: with the pane away, what narrows every list still shows -->
						{#if !shell.docked}<PaneButton />{@render everything()}{/if}
					{:else if own === 'classic' && !shell.phone}
						<Button
							variant="ghost"
							size="icon"
							aria-label={paneOpen ? 'Hide the pane' : 'Show the pane'}
							aria-pressed={paneOpen}
							title={view ? `${view.label}: its pages` : 'Sessions'}
							data-testid="pane-button"
							onclick={() => shell.togglePane()}
						>
							<PanelLeftIcon />
						</Button>
					{/if}
					{#if topbar.content}
						<div class="@container/head flex min-w-0 flex-1 items-center">
							{@render topbar.content()}
						</div>
					{:else if !shell.phone}
						<div class="@container/bar flex min-w-0 flex-1 items-center">
							<PageBar title={item?.label ?? title} />
						</div>
					{:else}
						<h1 class="truncate px-1 text-sm font-semibold">{item?.label ?? title}</h1>
					{/if}
					<!-- NOTE: the same place on every page: the last but for the button of the panel beside it -->
					{#if topbar.menu && !shell.phone}<Actions menu={topbar.menu} />{/if}
					{#if !shell.phone}{@render ends()}{/if}
					{#if own === 'classic'}
						<div class="ml-auto flex shrink-0 items-center gap-1">
							{#if !shell.phone}<ScopeChip always />{/if}
							<PrivateChip />
							{#if !shell.phone || live.conn.kind !== 'live'}<ConnState />{/if}
							{#if shell.phone}{@render ends()}{/if}
							{#if shell.phone && !inSession}<ScopeSheet />{/if}
							<Button
								variant="ghost"
								size="icon"
								aria-label="Search (Ctrl k)"
								title="Search (Ctrl k)"
								onclick={() => palette.show()}
							>
								<SearchIcon />
							</Button>
							{#if topbar.menu && shell.phone}<Actions menu={topbar.menu} />{/if}
						</div>
					{/if}
				</header>
				{#if shell.phone && rangeState.applies}
					<div class="flex items-center border-b px-2 py-1.5"><RangePicker /></div>
				{/if}
				<!-- NOTE: the page scrolls here, not the window: the rail and the bar stay put -->
				<!-- NOTE: `relative`, or what is absolute in a page stretches the window -->
				<main
					class="relative min-h-0 flex-1 overflow-y-auto"
					bind:this={mainEl}
					data-back={behind}
					data-back-strength={shared.get<string>('appearance.background_strength')}
				>
					{#if Object.keys(shared.differing).length && !page.url.pathname.startsWith('/settings')}
						<p
							class="border-b bg-warning/10 px-3 py-1.5 text-sm"
							role="status"
							data-testid="settings-differing-hint"
						>
							Some settings are shared between your devices now, and this device had its own.
							<a class="underline" href="/settings">Pick which to keep</a>
						</p>
					{/if}
					{#if older}
						<p class="p-4 text-sm text-muted-foreground" role="status" data-testid="area-newer">
							{title} is newer than this hub (protocol {live.hub?.protocol}, it takes {area?.since}).
							No permission changes that: update the hub, or look at the page on a copy of its data
							(<code>just live up copy</code>).
						</p>
					{:else if unread}
						<p class="p-4 text-sm text-muted-foreground" role="status" data-testid="area-denied">
							{access.who} may not read {title}: missing <code>{unread}</code>.
						</p>
					{:else if !access.pending}
						{@render children()}
					{/if}
				</main>
				{#if shell.phone && !inSession}<TabBar />{/if}
			</div>
		</div>
	</div>
</TooltipProvider>

<ActivityBar />
<LoginDialog />
<CommandPalette />
<HelpDialog />
<NotePanel />
<StartSheet />
<WorkspaceDialogs />
<SessionDialogs />
<RenameDialog />
<ProjectDialog />
<EndShell />
<ContextMenu />
<Told />
