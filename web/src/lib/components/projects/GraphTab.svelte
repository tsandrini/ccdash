<script lang="ts">
	// The graph tab, for exploring. The bar narrows what is shown: full-text
	// search (the search of Projects and Ctrl k), kinds, retired notes,
	// projects, isolated notes; Display sets how it looks and moves, in 2D or
	// 3D. A click selects a note: the inspector beside the graph shows what
	// it links to, opens a local graph around it or the shortest way to
	// another note. The slider plays the growth over time. Keys: `/` search,
	// `n` next match, `l` local graph, `p` path, `f` full screen, `d` 2D or
	// 3D, `0` fit, Esc steps back. `?note=<slug>` selects a note on arrival.
	import { tick, untrack } from 'svelte';
	import { page } from '$app/state';
	import ExpandIcon from '@lucide/svelte/icons/expand';
	import GaugeIcon from '@lucide/svelte/icons/gauge';
	import MinusIcon from '@lucide/svelte/icons/minus';
	import PanelRightIcon from '@lucide/svelte/icons/panel-right';
	import PauseIcon from '@lucide/svelte/icons/pause';
	import PlayIcon from '@lucide/svelte/icons/play';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import ScanIcon from '@lucide/svelte/icons/scan';
	import ShrinkIcon from '@lucide/svelte/icons/shrink';
	import SlidersHorizontalIcon from '@lucide/svelte/icons/sliders-horizontal';
	import SquareIcon from '@lucide/svelte/icons/square';
	import VideoIcon from '@lucide/svelte/icons/video';
	import XIcon from '@lucide/svelte/icons/x';
	import type { Graph, GraphNode, LinkKind, NoteKind } from '#lib/api/types.js';
	import { background, Unauthorized } from '#lib/api/client.js';
	import { fetchGraph } from '#lib/api/index.js';
	import ResizeHandle from '#lib/components/app/ResizeHandle.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import * as Popover from '#lib/components/ui/popover/index.js';
	import { Toggle } from '#lib/components/ui/toggle/index.js';
	import { shell } from '#lib/shell.svelte.js';
	import { fmtBytes, fmtDate, plural } from '#lib/format.js';
	import {
		clusterColour,
		clusterLegend,
		clusters,
		components,
		degree,
		hubs,
		indexById,
		neighbourhood,
		pathEdges,
		projectColours,
		rankScale,
		shortestPath,
		shownGraph,
		skeleton,
		slugIndex,
		type GraphShape,
		type OrphanFilter,
		type Swatch
	} from '#lib/graph.js';
	import {
		FILM_FPS,
		FILM_SIZES,
		filmKinds,
		filmName,
		saveFile,
		startFilm,
		type Film,
		type FilmKind,
		type FilmSize
	} from '#lib/graph-film.js';
	import {
		BACKDROPS,
		backdropInk,
		fitted,
		inkWell,
		paintBackdrop,
		paintCaption
	} from '#lib/graph-paint.js';
	import { MAX_Q } from '#lib/list.js';
	import { live } from '#lib/live/store.svelte.js';
	import { KIND_COLOR, KIND_LABEL, KINDS } from '#lib/notes.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { NoteSearch } from '#lib/notesearch.svelte.js';
	import { prefs, type GraphColour, type GraphLayout, type GraphSize } from '#lib/prefs.svelte.js';
	import GraphBackdrop from './GraphBackdrop.svelte';
	import GraphInspector from './GraphInspector.svelte';
	import NoteGraph from './NoteGraph.svelte';
	import NoteGraph3D from './NoteGraph3D.svelte';

	/** Matches marked: as many as the hub gives at once. */
	const MATCHES = 1000;
	const DEPTHS = [1, 2, 3, 4];
	const LINK_KINDS: [LinkKind, string][] = [
		['mentions', 'Mentions'],
		['relates', 'Relates'],
		['supersedes', 'Supersedes'],
		['blocks', 'Blocks']
	];
	const COLOURS: [GraphColour, string][] = [
		['kind', 'Kind'],
		['project', 'Project'],
		['age', 'Age'],
		['links', 'Links'],
		['recalls', 'Recalls'],
		['cluster', 'Cluster']
	];
	/** How many clusters are outlined and have their best connected note marked. */
	const OUTLINED = 10;
	/** How long a note counts as new while the growth plays, in seconds of it. */
	const FRESH_S = 0.5;
	const SIZES: [GraphSize, string][] = [
		['recalls', 'Recalls'],
		['links', 'Links'],
		['same', 'Same']
	];
	const LAYOUTS: [GraphLayout, string][] = [
		['force', 'Free'],
		['clusters', 'By project'],
		['timeline', 'Timeline']
	];
	const ORPHANS: [OrphanFilter, string][] = [
		['all', 'All notes'],
		['hide', 'Linked only'],
		['only', 'Unlinked only']
	];

	let { ws, project }: { ws: string; project: string | null } = $props();

	let graph = $state.raw<Graph | null>(null);
	let error = $state('');
	let retired = $state(false);
	let kinds = $state<Record<NoteKind, boolean>>({
		memory: true,
		issue: true,
		doc: true,
		report: true,
		progress: true
	});
	let links = $state<Record<LinkKind, boolean>>({
		mentions: true,
		relates: true,
		supersedes: true,
		blocks: true
	});
	let orphans = $state<OrphanFilter>('all');
	let pickedProject = $state<string | null>(null);
	let projectSet = $state(false);
	/** Upper bound on `created_at`; null = everything. */
	let until = $state<number | null>(null);
	let playing = $state(false);

	let query = $state('');
	let onlyMatches = $state(false);
	let matchAt = $state(-1);
	let selectedId = $state<number | null>(null);
	/** The local graph's note and how far it reaches. */
	let focusId = $state<number | null>(null);
	let depth = $state(2);
	/** Picking the other end of a path, from this note. */
	let pathFrom = $state<number | null>(null);
	/** The two ends of a found path. */
	let pathEnds = $state<[number, number] | null>(null);

	let full = $state(false);
	let nativeFull = false;
	let inspector = $state(true);
	/** Why 3D could not draw; 2D stands in. */
	let failed3d = $state('');
	let view2d = $state<NoteGraph | null>(null);
	let view3d = $state<NoteGraph3D | null>(null);
	let searchBox = $state<HTMLInputElement | null>(null);

	const search = new NoteSearch(() => ({ text: query, workspace: ws }), MATCHES);
	$effect(() => {
		search.retired = retired;
	});

	const look = $derived(prefs.graph);
	/**
	 * A part of the look as one object for as long as its content stays
	 * the same. `look` is a new object with every change of any part, and
	 * what reads it runs again: without this the layout would start over
	 * for a film's title.
	 */
	function steady<T>(read: () => T): () => T {
		let kept: T;
		let text = '';
		return () => {
			const now = read();
			const as = JSON.stringify(now);
			if (as !== text) [kept, text] = [now, as];
			return kept;
		};
	}
	const layout = $derived(look.layout);
	const physics = $derived.by(steady(() => look.physics));
	const structure = $derived.by(steady(() => look.structure));
	const marks = $derived.by(steady(() => look.marks));
	const colourBy = $derived(look.colour);
	const sizeBy = $derived(look.size);
	const in3d = $derived(look.view === '3d' && !failed3d);
	const canvas = $derived(in3d ? view3d : view2d);

	async function load() {
		try {
			graph = await fetchGraph(ws, retired ? 'active,stale,superseded,archived' : undefined);
			error = '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}

	/** The graph changed on the hub while a film was made of it. */
	let stale = false;
	$effect(() => {
		void ws;
		void retired;
		void live.notes.n;
		untrack(() => {
			// NOTE: a new graph lays itself out anew, which a film would show
			if (filming) stale = true;
			else if (graph) void background(load);
			else void load();
		});
	});

	// The project page starts scoped to its project; the workspace page to all.
	$effect(() => {
		void project;
		untrack(() => {
			if (!projectSet) pickedProject = project;
		});
	});

	const all = $derived(graph?.nodes ?? []);
	const byId = $derived(indexById(all));
	const bySlug = $derived(slugIndex(all));
	const projectsSeen = $derived([...new Set(all.map((n) => n.project ?? ''))].sort());
	const span = $derived.by(() => {
		const times = all.map((n) => n.created_at);
		return times.length ? [Math.min(...times), Math.max(...times)] : [0, 0];
	});

	/** The notes the search found, as ids; null while there is no search. */
	const matches = $derived.by(() => {
		const hits = search.shown;
		if (!hits) return null;
		const ids = hits.map((h) => bySlug.get(h.slug)).filter((id) => id !== undefined);
		return new Set(ids);
	});
	const times = $derived(all.map((n) => n.created_at).sort((a, b) => a - b));
	/** The newest of the sorted times that is not after `at`, as its place; -1: none. */
	function lastUpTo(at: number): number {
		let low = 0;
		let high = times.length;
		while (low < high) {
			const mid = (low + high) >> 1;
			if (times[mid] <= at) low = mid + 1;
			else high = mid;
		}
		return low - 1;
	}
	/** `until` as the newest note it lets in: what is shown changes with a
	 * note appearing, not with every frame of the growth. */
	const cut = $derived(until === null ? null : (times[lastUpTo(until)] ?? until));
	/** From when on a note counts as new, while the growth is not at its
	 * end: what appeared in the last moments of the run, at its pace. */
	const freshFrom = $derived.by(() => {
		if (until === null || !look.play.fresh) return null;
		const since = moment(shareOf(until) - FRESH_S / look.play.seconds);
		return times[lastUpTo(since) + 1] ?? null;
	});
	const filter = $derived({
		kinds,
		project: pickedProject,
		links,
		orphans,
		focus: focusId,
		depth,
		matches,
		only: onlyMatches
	});
	/** What the filters leave of the graph, at the end of its growth. */
	const whole = $derived(
		shownGraph({ nodes: all, edges: graph?.edges ?? [] }, { ...filter, until: null })
	);
	/** What of it there is by now: the same while the growth is at its end. */
	const shown = $derived(
		cut === null
			? whole
			: shownGraph({ nodes: all, edges: graph?.edges ?? [] }, { ...filter, until: cut })
	);
	const visibleIds = $derived(new Set(shown.nodes.map((n) => n.id)));
	const wholeIds = $derived(new Set(whole.nodes.map((n) => n.id)));
	/** The growth plays in place: the layout is the whole graph's and the
	 * notes appear where they end up. Not where a filter shows a note
	 * early that the whole graph does not have (the notes without a link). */
	const inPlace = $derived(
		look.play.still && (shown === whole || shown.nodes.every((n) => wholeIds.has(n.id)))
	);
	/** The graph the views lay out. */
	const stage = $derived(inPlace ? whole : shown);
	const born = $derived(inPlace && shown !== whole ? visibleIds : null);
	/** The matches on show, in the hub's order, for `n`. */
	const matchList = $derived(
		(search.shown ?? [])
			.map((h) => bySlug.get(h.slug))
			.filter((id): id is number => id !== undefined && visibleIds.has(id))
	);
	const selected = $derived(selectedId !== null ? (byId.get(selectedId) ?? null) : null);
	const path = $derived(
		pathEnds ? (shortestPath(pathEnds[0], pathEnds[1], shown.adj) ?? []) : null
	);
	const pathLinks = $derived(path?.length ? pathEdges(path) : null);
	const lit = $derived.by(() => {
		if (path?.length) return new Set(path);
		if (selectedId !== null && visibleIds.has(selectedId)) {
			return neighbourhood(selectedId, 1, shown.adj);
		}
		return matches && !onlyMatches ? matches : null;
	});
	const orphanCount = $derived(shown.nodes.filter((n) => !degree(shown.adj, n.id)).length);
	const parts = $derived(
		components(
			shown.nodes.map((n) => n.id),
			shown.adj
		).length
	);

	const fresh = $derived(
		freshFrom === null
			? null
			: new Set(shown.nodes.filter((n) => n.created_at >= freshFrom).map((n) => n.id))
	);
	const shownIds = $derived(shown.nodes.map((n) => n.id));
	/** The laid out graph's clusters: a growth in place keeps them through the run. */
	const stageGroups = $derived(
		structure.clusters
			? clusters(
					stage.nodes.map((n) => n.id),
					stage.adj
				)
			: null
	);
	const groups = $derived.by(() => {
		if (!structure.clusters && colourBy !== 'cluster') return null;
		return stage === shown && stageGroups ? stageGroups : clusters(shownIds, shown.adj);
	});
	/** The clusters the layout draws together: the laid out graph's, so a
	 * growth in place does not pull the layout about. */
	const gather = $derived(stageGroups?.all.slice(0, OUTLINED).map((c) => c.members) ?? null);
	/** What of the structure the views draw: the skeleton, the marked notes
	 * (the best connected, and each outlined cluster's), the outlines. */
	const shape = $derived.by((): GraphShape | null => {
		const { skeleton: bones, hubs: count, clusters: outlined } = structure;
		if (!bones && !count && !outlined) return null;
		const big = outlined && groups ? groups.all.slice(0, OUTLINED) : [];
		const marked = new Set([...hubs(shownIds, shown.adj, count), ...big.map((c) => c.hub)]);
		return {
			skeleton: bones ? skeleton(shownIds, shown.edges, shown.adj) : null,
			hubs: marked.size ? marked : null,
			groups: outlined
				? big.map((c) => ({ key: c.hub, colour: clusterColour(c), members: c.members }))
				: null
		};
	});

	const projectScale = $derived(projectColours(all));
	const scale = $derived.by((): { of: (n: GraphNode) => string; legend: Swatch[] } => {
		const ramp = (low: string, high: string, values: number[], value: (n: GraphNode) => number) => {
			const step = rankScale(values);
			return {
				of: (n: GraphNode) => step(value(n)),
				legend: [
					{ label: low, colour: 'var(--seq-1)' },
					{ label: high, colour: 'var(--seq-6)' }
				]
			};
		};
		switch (colourBy) {
			case 'project':
				return {
					of: (n) => projectScale.of.get(n.project ?? '') ?? 'var(--muted-foreground)',
					legend: projectScale.legend
				};
			case 'age':
				return ramp(
					'Oldest',
					'Newest',
					all.map((n) => n.created_at),
					(n) => n.created_at
				);
			case 'links':
				return ramp(
					'Fewest links',
					'Most links',
					shown.nodes.map((n) => degree(shown.adj, n.id)),
					(n) => degree(shown.adj, n.id)
				);
			case 'recalls':
				return ramp(
					'Least recalled',
					'Most recalled',
					all.map((n) => n.recalls),
					(n) => n.recalls
				);
			case 'cluster':
				return {
					of: (n) => clusterColour(groups?.of.get(n.id)),
					legend: clusterLegend(groups?.all ?? [], (c) => {
						const title = byId.get(c.hub)?.title ?? '';
						return title.length > 28 ? `${title.slice(0, 27)}…` : title;
					})
				};
			default:
				return { of: (n) => KIND_COLOR[n.kind], legend: [] };
		}
	});
	const baseRadius = $derived((n: GraphNode) => {
		if (sizeBy === 'same') return 5;
		if (sizeBy === 'links') return Math.min(16, 4 + Math.sqrt(degree(shown.adj, n.id)) * 2.2);
		return n.kind === 'progress' ? 3.5 : Math.min(14, 5 + Math.sqrt(n.recalls) * 2);
	});
	const radiusOf = $derived((n: GraphNode) => baseRadius(n) * marks.nodes);

	function select(node: GraphNode | null) {
		if (node && pathFrom !== null && pathFrom !== node.id) {
			pathEnds = [pathFrom, node.id];
			pathFrom = null;
		}
		selectedId = node?.id ?? null;
	}

	/** Selects a note from a list and brings it into view. */
	function walkTo(node: GraphNode) {
		select(node);
		canvas?.reveal(node.id);
	}

	const openNote = (node: GraphNode) => notePanel.show(ws, node.slug);

	function focusOn(node: GraphNode) {
		focusId = node.id;
		selectedId = node.id;
		pathEnds = null;
		pathFrom = null;
	}

	function startPath(node: GraphNode) {
		pathFrom = node.id;
		pathEnds = null;
	}

	function stepMatch(step: number) {
		if (!matchList.length) return;
		matchAt = (matchAt + step + matchList.length) % matchList.length;
		const node = byId.get(matchList[matchAt]);
		if (node) walkTo(node);
	}

	// A note named in the link, once it is there to select.
	let arrived = false;
	$effect(() => {
		const wanted = page.url.searchParams.get('note');
		if (!graph || arrived || !wanted) return;
		arrived = true;
		const id = bySlug.get(wanted);
		if (id === undefined) return;
		untrack(() => {
			selectedId = id;
			setTimeout(() => canvas?.reveal(id), 700);
		});
	});

	$effect(() => {
		void query;
		matchAt = -1;
	});

	async function enterFull() {
		full = true;
		try {
			// NOTE: the page, not the graph: the note panel and start sheet are portalled to `body`
			await document.documentElement.requestFullscreen();
			nativeFull = true;
		} catch {
			// a phone without the API: the graph still fills the window
			nativeFull = false;
		}
	}

	function leaveFull() {
		full = false;
		nativeFull = false;
		if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
	}

	$effect(() => () => {
		if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
	});

	function onfullscreenchange() {
		if (!document.fullscreenElement && nativeFull) {
			full = false;
			nativeFull = false;
		}
	}

	function stepBack(): boolean {
		if (pathFrom !== null) pathFrom = null;
		else if (pathEnds) pathEnds = null;
		else if (selectedId !== null) selectedId = null;
		else if (focusId !== null) focusId = null;
		else if (full) leaveFull();
		else return false;
		return true;
	}

	function onkeydown(event: KeyboardEvent) {
		if (event.ctrlKey || event.metaKey || event.altKey) return;
		const target = event.target as HTMLElement;
		if (target.closest('[role=dialog], [role=menu]')) return;
		if (target === searchBox) {
			if (event.key === 'Enter') {
				event.preventDefault();
				stepMatch(event.shiftKey ? -1 : 1);
			} else if (event.key === 'Escape') {
				query = '';
				searchBox?.blur();
			}
			return;
		}
		if (target.closest('input, textarea, select, [contenteditable]')) return;
		// NOTE: a film in the making is not steered: a key would end up in its frames
		if (filming) return;
		const handled = (() => {
			switch (event.key) {
				case '/':
					searchBox?.focus();
					return true;
				case 'n':
					stepMatch(1);
					return true;
				case 'N':
					stepMatch(-1);
					return true;
				case 'l':
					if (selected) focusOn(selected);
					return Boolean(selected);
				case 'p':
					if (selected) startPath(selected);
					return Boolean(selected);
				case 'f':
					if (full) leaveFull();
					else enterFull();
					return true;
				case 'd':
					prefs.setGraph({ view: look.view === '3d' ? '2d' : '3d' });
					return true;
				case '0':
					canvas?.fit();
					return true;
				case ' ':
					// NOTE: on a control Space is that control's own key
					if (span[1] <= span[0] || target.closest(CONTROLS)) return false;
					play();
					return true;
				case 'Enter':
					if (selected) openNote(selected);
					return Boolean(selected);
				case 'Escape':
					return stepBack();
			}
			return false;
		})();
		if (handled) event.preventDefault();
	}

	/** What takes Space itself when it has the focus. */
	const CONTROLS =
		'button, a, summary, [role="button"], [role="switch"], [role="checkbox"], [role="slider"], [role="tab"], [role="menuitem"], [role="option"]';
	/** How long a repeated run rests on the whole graph before it starts over. */
	const REST_MS = 1500;
	/** How long a film stays on the whole graph before it ends, in seconds. */
	const FILM_REST_S = 1.8;
	/** The 3D view's pixels for each of a film's, a side: its edges come out smooth. */
	const FILM_OVERSAMPLE = 2;
	const PACES: ['time' | 'notes', string][] = [
		['time', 'The calendar'],
		['notes', 'The notes']
	];
	/** The kinds of file this browser can make; null until it has been asked. */
	let filmCan = $state.raw<FilmKind[] | null>(null);
	let asked: Promise<FilmKind[]> | null = null;
	/** Asks the browser once, when a film first comes up. */
	const askFilmKinds = () =>
		(asked ??= filmKinds()
			.catch(() => [])
			.then((kinds) => (filmCan = kinds)));
	/** A film's day carries its year: the growth runs over more than one. */
	const FILM_DAY = new Intl.DateTimeFormat(undefined, { dateStyle: 'long' });
	const SIZES_OF_FILM = Object.entries(FILM_SIZES).map(([id, size]): [FilmSize, string] => [
		id as FilmSize,
		size.label
	]);
	let frame = 0;
	let filming = $state(false);
	/** A film in the making was asked to end with what it has. */
	let filmCut = false;
	/** The tab went away under a film in the making: nothing is saved. */
	let filmGone = false;
	/** What the last film came to. */
	let filmNote = $state('');
	let stageW = $state(0);
	let stageH = $state(0);
	/** The part of the stage the view takes while a film is made: the
	 * film's shape, as large as it fits. What it shows is the film's frame. */
	const filmBox = $derived.by(() => {
		if (!filming) return null;
		const { width, height } = FILM_SIZES[look.film.size];
		const { scale, x, y } = fitted({ width, height }, stageW, stageH);
		return { left: x, top: y, width: width * scale, height: height * scale };
	});

	/** The moment the growth is at after a share of its run, 0 to 1: by
	 * the calendar, or by the notes (each takes as long as any other). */
	function moment(share: number): number {
		const at = Math.max(0, Math.min(1, share));
		const [from, to] = span;
		if (look.play.pace !== 'notes' || times.length < 2) return from + (to - from) * at;
		const place = at * (times.length - 1);
		const i = Math.floor(place);
		const next = times[Math.min(times.length - 1, i + 1)];
		return times[i] + (next - times[i]) * (place - i);
	}
	/** `moment` backwards: the share of the run a moment is at. */
	function shareOf(time: number): number {
		const [from, to] = span;
		if (look.play.pace !== 'notes' || times.length < 2)
			return (time - from) / Math.max(1, to - from);
		return Math.max(0, lastUpTo(time)) / (times.length - 1);
	}

	function pause() {
		playing = false;
		cancelAnimationFrame(frame);
	}

	/** Plays the growth from where the slider stands (from the start when
	 * it stands at the end, or when asked to), at the speed the look has
	 * at each moment. */
	function start(fromTheStart = false) {
		cancelAnimationFrame(frame);
		playing = true;
		let at = !fromTheStart && until !== null && until < span[1] ? shareOf(until) : 0;
		// in place the camera takes the whole graph in once, before the notes go: it then holds still
		if (at === 0 && look.play.still && look.play.follow) {
			if (in3d) view3d?.fit();
			else view2d?.fit();
		}
		if (fromTheStart) until = moment(0);
		let last = performance.now();
		let rest = 0;
		const step = (now: number) => {
			if (!playing) return;
			// NOTE: a frame's time can lie before the click that started the run
			at = Math.min(1, at + Math.max(0, now - last) / (look.play.seconds * 1000));
			last = now;
			until = at < 1 ? moment(at) : null;
			if (at >= 1) {
				if (!look.play.repeat) {
					playing = false;
					return;
				}
				rest ||= now + REST_MS;
				if (now >= rest) {
					at = 0;
					rest = 0;
				}
			}
			frame = requestAnimationFrame(step);
		};
		frame = requestAnimationFrame(step);
	}

	const play = () => (playing ? pause() : start());

	const nextFrame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
	const soon = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
	/** Lets the page draw and take clicks, without a timer's least wait. */
	const breathe = () =>
		new Promise<void>((resolve) => {
			const channel = new MessageChannel();
			channel.port1.onmessage = () => resolve();
			channel.port2.postMessage(null);
		});

	/** Resolves once the views have taken a new size of the stage. */
	async function resized() {
		await tick();
		// the views hear of their size after the page's next frame
		await nextFrame();
		await nextFrame();
	}
	/** Brings the whole graph into view at once. */
	const fitNow = () => (in3d ? view3d?.fit(0) : view2d?.fit());

	/** Resolves once the view shows the moment `until` was just set to. */
	async function shownNow() {
		await tick();
		if (in3d) {
			// the 3D library takes a change in a moment and draws it with its next frame
			await soon(2);
			await nextFrame();
		} else if (!inPlace) {
			// a layout that moves takes one step with every frame of the page
			await nextFrame();
		} else await breathe();
	}

	/**
	 * Makes a video of the growth and saves it: one run from the start as
	 * long as the look's, then a moment on the whole graph. It is made a
	 * frame at a time, each waited for, so it is as smooth as its frame
	 * rate however long a frame takes. A second call ends it with what
	 * there is.
	 */
	async function film() {
		if (filming) return void (filmCut = true);
		const kinds = await askFilmKinds();
		const kind = kinds.find((k) => k.ext === look.film.kind) ?? kinds[0];
		if (!kind || !canvas || !stageW || !stageH) return;
		const { width, height } = FILM_SIZES[look.film.size];
		const sheet = document.createElement('canvas');
		const ground = document.createElement('canvas');
		sheet.width = ground.width = width;
		sheet.height = ground.height = height;
		const ctx = sheet.getContext('2d');
		const under = ground.getContext('2d');
		if (!ctx || !under) return;
		pause();
		const was3d = in3d;
		filming = true;
		filmCut = false;
		filmNote = 'Starting…';
		await resized();
		// the graph as it ends up: a layout that still moves would drift through the film
		if (in3d) {
			filmNote = 'Letting the layout come to rest…';
			await view3d?.rest();
			filmNote = 'Starting…';
		} else view2d?.settle();
		const ink = backdropInk();
		const well = inkWell();
		const font = getComputedStyle(document.body).fontFamily;
		paintBackdrop(under, width, height, look.backdrop, ink);
		let reel: Film;
		try {
			reel = await startFilm(sheet, kind);
		} catch (e) {
			filmNote = `No film: ${(e as Error).message}.`;
			filming = false;
			return;
		}
		// the film's pixels for each of the 3D view's, and more
		const scale = 1 / fitted({ width, height }, stageW, stageH).scale;
		const plain = in3d ? view3d?.sharpen(scale * FILM_OVERSAMPLE) : undefined;
		if (look.play.follow) fitNow();
		const run = Math.max(1, Math.round(look.play.seconds * FILM_FPS));
		const all = run + Math.round(FILM_REST_S * FILM_FPS);
		let made = 0;
		try {
			for (let i = 0; i < all && !filmCut; i++, made++) {
				if (i % 6 === 0) filmNote = `Frame ${i + 1} of ${all}`;
				const at = i < run ? moment(i / run) : null;
				// growth in place shows the same picture until the moment moves
				if (i > 0 && inPlace && at === until) {
					await reel.frame();
					continue;
				}
				until = at;
				await shownNow();
				if (filmGone) break;
				if (in3d !== was3d) throw new Error('the view changed meanwhile');
				ctx.drawImage(ground, 0, 0);
				if (in3d) view3d?.draw(ctx, width, height);
				else view2d?.draw(ctx, width, height, well, font);
				paintCaption(
					ctx,
					width,
					height,
					{
						title: look.film.title.trim(),
						date: look.film.date ? FILM_DAY.format(new Date(until ?? span[1])) : null,
						counts: look.film.counts
							? `${plural(shown.nodes.length, 'note')} · ${plural(shown.edges.length, 'link')}`
							: null,
						progress: until === null ? 1 : shareOf(until)
					},
					ink,
					font
				);
				await reel.frame();
			}
			if (filmGone) await reel.cancel();
			else if (made) {
				const file = await reel.finish();
				saveFile(file, filmName(look.film.title, ws, kind.ext));
				filmNote = `Saved a ${kind.label} of ${fmtBytes(file.size)}.`;
			} else {
				await reel.cancel();
				filmNote = 'Ended before its first frame: nothing to save.';
			}
		} catch (e) {
			await reel.cancel().catch(() => {});
			filmNote = `The film was not saved: ${(e as Error).message}`;
		} finally {
			plain?.();
			until = null;
			filming = false;
			if (stale) {
				stale = false;
				void load();
			}
			if (look.play.follow && !filmGone) {
				await resized();
				fitNow();
			}
		}
	}

	$effect(() => () => {
		cancelAnimationFrame(frame);
		filmCut = filmGone = true;
	});

	/** The marks as drawn now: a film may leave the titles out. */
	const marksNow = $derived(filming && !look.film.titles ? { ...marks, labels: 0 } : marks);
	/** The camera goes with a layout that grows while it plays. */
	const following = $derived(look.play.follow && !look.play.still && (playing || filming));
	const setFilm = (changes: Partial<typeof look.film>) =>
		prefs.setGraph({ film: { ...look.film, ...changes } });
	const setStructure = (changes: Partial<typeof look.structure>) =>
		prefs.setGraph({ structure: { ...look.structure, ...changes } });
	const setMarks = (changes: Partial<typeof look.marks>) =>
		prefs.setGraph({ marks: { ...look.marks, ...changes } });
	const setBackdrop = (changes: Partial<typeof look.backdrop>) =>
		prefs.setGraph({ backdrop: { ...look.backdrop, ...changes } });
	const setPlay = (changes: Partial<typeof look.play>) =>
		prefs.setGraph({ play: { ...look.play, ...changes } });

	const setPhysics = (changes: Partial<typeof look.physics>) =>
		prefs.setGraph({ physics: { ...look.physics, ...changes } });
</script>

<svelte:window {onkeydown} />
<svelte:document {onfullscreenchange} />

{#snippet choice<T extends string>(
	name: string,
	value: T,
	options: [T, string][],
	set: (v: T) => void
)}
	<div class="flex flex-col gap-1">
		<span class="text-xs text-muted-foreground">{name}</span>
		<div class="flex flex-wrap gap-1">
			{#each options as [id, label] (id)}
				<Button
					size="xs"
					variant={value === id ? 'secondary' : 'ghost'}
					aria-pressed={value === id}
					onclick={() => set(id)}>{label}</Button
				>
			{/each}
		</div>
	</div>
{/snippet}

{#snippet slider(
	name: string,
	value: number,
	min: number,
	max: number,
	step: number,
	set: (v: number) => void
)}
	<label class="flex flex-col gap-1 text-xs text-muted-foreground">
		<span class="flex justify-between"
			>{name}<span class="text-foreground tabular-nums">{value}</span></span
		>
		<input
			type="range"
			class="accent-primary"
			{min}
			{max}
			{step}
			{value}
			oninput={(e) => set(Number((e.currentTarget as HTMLInputElement).value))}
		/>
	</label>
{/snippet}

<div
	class={full ? 'fixed inset-0 z-40 flex flex-col gap-2 bg-background p-2' : 'flex flex-col gap-3'}
>
	<div class="flex flex-wrap items-center gap-2 text-xs">
		<Input
			bind:ref={searchBox}
			type="search"
			bind:value={query}
			placeholder="Search notes… ( / )"
			aria-label="Search the graph"
			maxlength={MAX_Q}
			class="h-8 w-52 text-xs"
		/>
		{#if matches}
			<span class="text-muted-foreground tabular-nums"
				>{search.searching
					? 'Searching…'
					: `${matchAt >= 0 ? `${matchAt + 1} of ` : ''}${plural(matchList.length, 'match', 'matches')}`}</span
			>
			{#if matchList.length > 1}
				<Button variant="ghost" size="xs" title="Next match (n)" onclick={() => stepMatch(1)}
					>Next</Button
				>
			{/if}
			<Toggle size="sm" variant="outline" bind:pressed={onlyMatches}>Only matches</Toggle>
		{/if}
		{#each KINDS as kind (kind)}
			<Toggle
				size="sm"
				variant="outline"
				pressed={kinds[kind]}
				onPressedChange={(on) => (kinds = { ...kinds, [kind]: on })}
				aria-label={KIND_LABEL[kind]}
			>
				<i
					class="inline-block size-2 rounded-full"
					style="background: {KIND_COLOR[kind]}"
					aria-hidden="true"
				></i>
				{KIND_LABEL[kind]}
			</Toggle>
		{/each}
		<Toggle size="sm" variant="outline" bind:pressed={retired}>Retired notes</Toggle>
		{#if projectsSeen.length > 1}
			<select
				class="h-8 rounded-lg border border-input bg-transparent px-2 text-xs dark:bg-input/30"
				value={pickedProject ?? '*'}
				onchange={(e) => {
					const v = (e.currentTarget as HTMLSelectElement).value;
					pickedProject = v === '*' ? null : v;
					projectSet = true;
				}}
				aria-label="Project"
			>
				<option value="*">All projects</option>
				{#each projectsSeen as p (p)}<option value={p}>{p || 'Workspace-wide'}</option>{/each}
			</select>
		{/if}
		<select
			class="h-8 rounded-lg border border-input bg-transparent px-2 text-xs dark:bg-input/30"
			bind:value={orphans}
			aria-label="Notes without a link"
		>
			{#each ORPHANS as [id, label] (id)}<option value={id}>{label}</option>{/each}
		</select>
		<span class="ml-auto flex items-center gap-1.5">
			<span class="text-muted-foreground tabular-nums"
				>{plural(shown.nodes.length, 'note')} · {plural(shown.edges.length, 'link')}</span
			>
			<Popover.Root>
				<Popover.Trigger>
					{#snippet child({ props })}
						<Button variant="outline" size="sm" {...props}>
							<SlidersHorizontalIcon /> Display
						</Button>
					{/snippet}
				</Popover.Trigger>
				<Popover.Content
					align="end"
					class="flex max-h-[min(78vh,44rem)] w-80 flex-col gap-3 overflow-y-auto p-3"
				>
					{@render choice('Colour', look.colour, COLOURS, (colour) => prefs.setGraph({ colour }))}
					{@render choice('Size', look.size, SIZES, (size) => prefs.setGraph({ size }))}
					{#if !in3d}
						{@render choice('Layout', look.layout, LAYOUTS, (layout) => prefs.setGraph({ layout }))}
					{/if}
					<div class="flex flex-col gap-1">
						<span class="text-xs text-muted-foreground">Links</span>
						<div class="flex flex-wrap gap-1">
							{#each LINK_KINDS as [kind, label] (kind)}
								<Toggle
									size="sm"
									variant="outline"
									pressed={links[kind]}
									onPressedChange={(on) => (links = { ...links, [kind]: on })}>{label}</Toggle
								>
							{/each}
						</div>
					</div>
					<div class="flex flex-col gap-1">
						<span class="text-xs text-muted-foreground">Structure</span>
						<div class="flex flex-wrap gap-1">
							<Toggle
								size="sm"
								variant="outline"
								pressed={look.structure.skeleton}
								onPressedChange={(on) => setStructure({ skeleton: on })}>Skeleton</Toggle
							>
							<Toggle
								size="sm"
								variant="outline"
								pressed={look.structure.clusters}
								onPressedChange={(on) => setStructure({ clusters: on })}>Clusters</Toggle
							>
						</div>
					</div>
					{@render slider('Hubs marked', look.structure.hubs, 0, 30, 1, (count) =>
						setStructure({ hubs: count })
					)}
					{@render slider('Note size', look.marks.nodes, 0.4, 3, 0.1, (nodes) =>
						setMarks({ nodes })
					)}
					{@render slider('Link strength', look.marks.links, 0.1, 3, 0.1, (strength) =>
						setMarks({ links: strength })
					)}
					{@render slider('Titles', look.marks.labels, 0, 3, 0.25, (labels) =>
						setMarks({ labels })
					)}
					{@render slider('Repulsion', look.physics.repulsion, 5, 200, 5, (repulsion) =>
						setPhysics({ repulsion })
					)}
					{@render slider('Link length', look.physics.distance, 5, 120, 5, (distance) =>
						setPhysics({ distance })
					)}
					{@render slider('Gravity', look.physics.gravity, 0, 0.3, 0.01, (gravity) =>
						setPhysics({ gravity })
					)}
					{@render choice('Backdrop', look.backdrop.kind, BACKDROPS, (kind) =>
						setBackdrop({ kind })
					)}
					{#if look.backdrop.kind !== 'plain'}
						{@render slider('Backdrop strength', look.backdrop.strength, 0, 1, 0.05, (strength) =>
							setBackdrop({ strength })
						)}
					{/if}
					<Button variant="ghost" size="xs" class="self-start" onclick={() => prefs.resetGraph()}
						>Reset</Button
					>
				</Popover.Content>
			</Popover.Root>
			<span class="flex overflow-hidden rounded-lg border">
				{#each ['2d', '3d'] as const as v (v)}
					<button
						type="button"
						class="px-2 py-1.5 text-xs uppercase {look.view === v
							? 'bg-secondary text-secondary-foreground'
							: 'text-muted-foreground hover:bg-accent/40'}"
						aria-pressed={look.view === v}
						title="Switch view (d)"
						disabled={filming}
						onclick={() => {
							failed3d = '';
							prefs.setGraph({ view: v });
						}}>{v}</button
					>
				{/each}
			</span>
			<Button
				variant="outline"
				size="icon-sm"
				aria-label={inspector ? 'Hide the side panel' : 'Show the side panel'}
				aria-pressed={inspector}
				title="Side panel"
				onclick={() => (inspector = !inspector)}
			>
				<PanelRightIcon />
			</Button>
			<Button
				variant="outline"
				size="icon-sm"
				aria-label={full ? 'Leave full screen' : 'Full screen'}
				title="Full screen (f)"
				onclick={() => (full ? leaveFull() : enterFull())}
			>
				{#if full}<ShrinkIcon />{:else}<ExpandIcon />{/if}
			</Button>
		</span>
	</div>
	{#if failed3d}
		<p class="text-xs text-warning" role="status">3D cannot draw here: {failed3d}. Showing 2D.</p>
	{/if}
	{#if error}
		<p class="text-sm text-critical" role="alert">{error}</p>
	{:else if !graph}
		<p class="text-sm text-muted-foreground">Loading…</p>
	{:else}
		<div
			class="grid min-h-0 flex-1 gap-2 {inspector ? 'lg:grid-cols-[minmax(0,1fr)_auto]' : ''} {full
				? 'grid-rows-[minmax(0,1fr)]'
				: ''}"
		>
			<div
				class="relative overflow-hidden rounded-lg border bg-card {full
					? 'min-h-0'
					: 'h-[68vh] min-h-72'}"
				bind:clientWidth={stageW}
				bind:clientHeight={stageH}
			>
				{#if look.backdrop.kind !== 'plain'}
					<GraphBackdrop look={look.backdrop} />
				{/if}
				<div
					class={['absolute', filmBox ? 'pointer-events-none ring-1 ring-border' : 'inset-0']}
					style:left={filmBox ? `${filmBox.left}px` : undefined}
					style:top={filmBox ? `${filmBox.top}px` : undefined}
					style:width={filmBox ? `${filmBox.width}px` : undefined}
					style:height={filmBox ? `${filmBox.height}px` : undefined}
					data-testid="graph-view"
				>
					{#if in3d}
						<NoteGraph3D
							bind:this={view3d}
							clear={look.backdrop.kind !== 'plain'}
							nodes={stage.nodes}
							edges={stage.edges}
							adj={shown.adj}
							{born}
							colour={scale.of}
							radius={radiusOf}
							{lit}
							path={pathLinks}
							selected={selectedId}
							{physics}
							{shape}
							{fresh}
							marks={marksNow}
							follow={following}
							onselect={select}
							onopen={openNote}
							onfail={(why) => (failed3d = why)}
						/>
					{:else}
						<NoteGraph
							bind:this={view2d}
							nodes={stage.nodes}
							edges={stage.edges}
							adj={shown.adj}
							{born}
							{gather}
							colour={scale.of}
							radius={radiusOf}
							{lit}
							path={pathLinks}
							selected={selectedId}
							{layout}
							{physics}
							{shape}
							{fresh}
							marks={marksNow}
							follow={following}
							onselect={select}
							onopen={openNote}
						/>
					{/if}
				</div>
				<div class="absolute top-2 left-2 flex max-w-[70%] flex-col items-start gap-1 text-xs">
					{#if focusId !== null}
						<div class="flex items-center gap-1.5 rounded-md border bg-popover px-2 py-1 shadow-sm">
							<span class="max-w-52 truncate"
								>Around <b class="font-medium">{byId.get(focusId)?.title ?? 'a note'}</b></span
							>
							<span class="flex" role="group" aria-label="Links away">
								{#each DEPTHS as d (d)}
									<Button
										size="xs"
										variant={depth === d ? 'secondary' : 'ghost'}
										class="h-5 min-w-5 px-1"
										aria-pressed={depth === d}
										title={plural(d, 'link') + ' away'}
										onclick={() => (depth = d)}>{d}</Button
									>
								{/each}
							</span>
							<Button
								variant="ghost"
								size="icon-xs"
								aria-label="Show every note"
								onclick={() => (focusId = null)}><XIcon /></Button
							>
						</div>
					{/if}
					{#if pathFrom !== null}
						<div class="flex items-center gap-1.5 rounded-md border bg-popover px-2 py-1 shadow-sm">
							<span class="max-w-60 truncate"
								>Pick a note: the way from <b class="font-medium">{byId.get(pathFrom)?.title}</b
								></span
							>
							<Button
								variant="ghost"
								size="icon-xs"
								aria-label="Cancel"
								onclick={() => (pathFrom = null)}><XIcon /></Button
							>
						</div>
					{/if}
					{#if pathEnds}
						<Button variant="outline" size="xs" class="bg-popover" onclick={() => (pathEnds = null)}
							><XIcon /> Clear the path</Button
						>
					{/if}
				</div>
				<div class="absolute top-2 right-2 flex flex-col gap-1">
					<Button
						variant="outline"
						size="icon-sm"
						aria-label="Zoom in"
						onclick={() => canvas?.zoomBy(1.3)}
					>
						<PlusIcon />
					</Button>
					<Button
						variant="outline"
						size="icon-sm"
						aria-label="Zoom out"
						onclick={() => canvas?.zoomBy(1 / 1.3)}
					>
						<MinusIcon />
					</Button>
					<Button
						variant="outline"
						size="icon-sm"
						aria-label="Fit"
						title="Fit (0)"
						onclick={() => canvas?.fit()}
					>
						<ScanIcon />
					</Button>
				</div>
				{#if look.layout === 'timeline' && !in3d}
					<p
						class="pointer-events-none absolute right-2 bottom-1.5 left-2 flex justify-between text-xs text-muted-foreground"
					>
						<span>← oldest</span><span>newest →</span>
					</p>
				{/if}
				{#if !shown.nodes.length}
					<p class="absolute inset-0 grid place-items-center text-sm text-muted-foreground">
						Nothing to show with these filters.
					</p>
				{/if}
			</div>
			{#if inspector}
				<div class="relative grid min-h-0 min-w-0 grid-rows-[minmax(0,1fr)] lg:w-76">
					{#if shell.size === 'roomy'}
						<ResizeHandle
							name="graph-side"
							label="The side panel"
							edge="left"
							min={14}
							max={30}
							class="-left-2.25"
						/>
					{/if}
					<GraphInspector
						{ws}
						nodes={shown.nodes}
						{byId}
						adj={shown.adj}
						{parts}
						orphans={orphanCount}
						{selected}
						{path}
						pathFrom={pathFrom !== null ? (byId.get(pathFrom) ?? null) : null}
						onselect={walkTo}
						onopen={openNote}
						onfocus={focusOn}
						onpath={startPath}
						class={full ? 'max-h-full' : 'max-h-[68vh]'}
					/>
				</div>
			{/if}
		</div>
		{#if span[1] > span[0]}
			<div class="flex items-center gap-2 text-xs">
				<Button
					variant="outline"
					size="icon-sm"
					aria-label={playing ? 'Pause' : 'Play the growth'}
					disabled={filming}
					onclick={play}
				>
					{#if playing}<PauseIcon />{:else}<PlayIcon />{/if}
				</Button>
				<Popover.Root>
					<Popover.Trigger>
						{#snippet child({ props })}
							<Button
								variant="ghost"
								size="icon-sm"
								aria-label="How it plays"
								title="How it plays"
								data-testid="graph-play-options"
								{...props}
							>
								<GaugeIcon />
							</Button>
						{/snippet}
					</Popover.Trigger>
					<Popover.Content align="start" side="top" class="flex w-72 flex-col gap-3 p-3">
						{@render slider('One run takes (seconds)', look.play.seconds, 3, 90, 1, (seconds) =>
							setPlay({ seconds })
						)}
						{@render choice('What moves evenly', look.play.pace, PACES, (pace) =>
							setPlay({ pace })
						)}
						<div class="flex flex-wrap gap-1">
							<Toggle
								size="sm"
								variant="outline"
								pressed={look.play.repeat}
								onPressedChange={(repeat) => setPlay({ repeat })}>Start over at the end</Toggle
							>
							<Toggle
								size="sm"
								variant="outline"
								pressed={look.play.fresh}
								onPressedChange={(fresh) => setPlay({ fresh })}>Light up what is new</Toggle
							>
							<Toggle
								size="sm"
								variant="outline"
								pressed={look.play.follow}
								onPressedChange={(follow) => setPlay({ follow })}>Keep it all in view</Toggle
							>
							<Toggle
								size="sm"
								variant="outline"
								pressed={look.play.still}
								onPressedChange={(still) => setPlay({ still })}>Grow in place</Toggle
							>
						</div>
					</Popover.Content>
				</Popover.Root>
				{#if filming}
					<Button
						variant="destructive"
						size="sm"
						title="End the film here"
						data-testid="graph-film-stop"
						onclick={film}
					>
						<SquareIcon /> Filming
					</Button>
				{:else}
					<Popover.Root onOpenChange={(open) => open && void askFilmKinds()}>
						<Popover.Trigger>
							{#snippet child({ props })}
								<Button
									variant="ghost"
									size="icon-sm"
									aria-label="Record the growth as a video"
									title="Record the growth as a video"
									data-testid="graph-film-options"
									{...props}
								>
									<VideoIcon />
								</Button>
							{/snippet}
						</Popover.Trigger>
						<Popover.Content align="start" side="top" class="flex w-80 flex-col gap-3 p-3">
							<label class="flex flex-col gap-1 text-xs text-muted-foreground">
								Title on the picture
								<Input
									value={look.film.title}
									placeholder="How my notes have grown"
									oninput={(e) => setFilm({ title: (e.currentTarget as HTMLInputElement).value })}
								/>
							</label>
							{@render choice('Picture', look.film.size, SIZES_OF_FILM, (size) =>
								setFilm({ size })
							)}
							{#if filmCan && filmCan.length > 1}
								{@render choice(
									'File',
									look.film.kind || filmCan[0].ext,
									filmCan.map((k): ['mp4' | 'webm', string] => [k.ext, k.label]),
									(kind) => setFilm({ kind })
								)}
							{/if}
							<div class="flex flex-col gap-1">
								<span class="text-xs text-muted-foreground">It shows</span>
								<div class="flex flex-wrap gap-1">
									<Toggle
										size="sm"
										variant="outline"
										pressed={look.film.date}
										onPressedChange={(date) => setFilm({ date })}>The day</Toggle
									>
									<Toggle
										size="sm"
										variant="outline"
										pressed={look.film.counts}
										onPressedChange={(counts) => setFilm({ counts })}>The counts</Toggle
									>
									<Toggle
										size="sm"
										variant="outline"
										pressed={look.film.titles}
										onPressedChange={(titles) => setFilm({ titles })}>The notes' titles</Toggle
									>
								</div>
							</div>
							{#if !filmCan}
								<p class="text-xs text-muted-foreground">Asking the browser what it can make…</p>
							{:else if filmCan.length}
								<Button size="sm" data-testid="graph-film-start" onclick={film}>
									<VideoIcon /> Make a film of {look.play.seconds} s and save
								</Button>
								<p class="text-xs text-muted-foreground">
									One run from the start with the view's colours, structure and backdrop, in a
									picture of its own size: the view takes its shape meanwhile. It is made a frame at
									a time, {FILM_FPS} to the second, and can take longer than it plays. The file is made
									on this device and goes nowhere else.
								</p>
							{:else}
								<p class="text-xs text-warning" role="status">This browser records no video.</p>
							{/if}
						</Popover.Content>
					</Popover.Root>
				{/if}
				{#if filmNote}
					<span class="shrink-0 text-muted-foreground" role="status">{filmNote}</span>
				{/if}
				<span class="w-20 shrink-0 text-muted-foreground tabular-nums">{fmtDate(span[0])}</span>
				<input
					type="range"
					class="flex-1 accent-foreground"
					min={span[0]}
					max={span[1]}
					step={Math.max(1, Math.round((span[1] - span[0]) / 500))}
					value={until ?? span[1]}
					disabled={filming}
					oninput={(e) => {
						pause();
						const v = Number((e.currentTarget as HTMLInputElement).value);
						until = v >= span[1] ? null : v;
					}}
					aria-label="Created before"
				/>
				<span class="w-20 shrink-0 text-right text-muted-foreground tabular-nums"
					>{fmtDate(until ?? span[1])}</span
				>
			</div>
		{/if}
		<p class="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted-foreground">
			{#each scale.legend as s, i (i)}
				<span class="inline-flex items-center gap-1.5"
					><i
						class="inline-block size-2 rounded-full"
						style="background: {s.colour}"
						aria-hidden="true"
					></i>{s.label}</span
				>
			{/each}
			<span>Size: {look.size === 'same' ? 'the same' : look.size}</span>
			<span
				><span class="inline-block w-5 border-t border-muted-foreground align-middle"></span> mentions</span
			>
			<span
				><span class="inline-block w-5 border-t border-dotted border-muted-foreground align-middle"
				></span> relates (progress on an issue)</span
			>
			<span
				><span
					class="inline-block w-5 border-t-2 border-dashed border-muted-foreground align-middle"
				></span> supersedes</span
			>
			<span
				><span class="inline-block w-5 border-t border-critical align-middle"></span> blocks</span
			>
			<span>Dashed ring: stale · faded: retired</span>
		</p>
	{/if}
</div>
