// Preferences. Those that stay on the device: theme, colour scheme and the
// machine whose wallpaper it follows, the text size, the shell's pane, the board
// grid, composer drafts, the last host, model and permission mode a session
// was started with. Those every device shares (the composer's keys and
// look, the vimrc, quick replies, templates, the photo size) are read from
// and written to the shared settings (`settings.svelte.ts`) under the names
// they always had here.

import { browser } from '$app/env';
import type { HostStatus, Palette } from './api/types';
import { access } from './access.svelte';
import type { Kept } from './draft-sync';
import { shared } from './settings.svelte';
import { WALLPAPER, isScheme, resolveScheme } from './theme';

/** Everything moves, things only fade, or nothing does either. */
export type Motion = 'normal' | 'reduced' | 'none';
const motionOf = (kept: string | null): Motion =>
	kept === 'reduced' || kept === 'none' ? kept : 'normal';

export type Theme = 'auto' | 'light' | 'dark';

const THEME_KEY = 'ccdash.theme';
const SCHEME_KEY = 'ccdash.scheme';
const WALL_HOST_KEY = 'ccdash.wallhost';
const PALETTE_KEY = 'ccdash.palette';
const CODE_WRAP_KEY = 'ccdash.codewrap';
const MOTION_KEY = 'ccdash.motion';
const DRAFT_KEY = 'ccdash.draft.';
/** What the hub had when it and the device's copy last agreed. */
const DRAFT_HUB_KEY = 'ccdash.draft-hub.';
const EDIT_HOST_KEY = 'ccdash.edithost';
const START_KEY = 'ccdash.start';
const REPORT_SIZE_KEY = 'ccdash.reportsize';
const TEXT_SIZE_KEY = 'ccdash.textsize';
const FORMAT_BAR_KEY = 'ccdash.formatbar';
const DICTATION_HOST_KEY = 'ccdash.dictationhost';
const VOLUME_KEY = 'ccdash.volume';

/** How photos are attached. */
export type AttachPrefs = {
	/** Photos are made smaller before the upload. */
	resize: boolean;
	/** Their longest side then, in pixels: what Claude sees at most. */
	edge: number;
};
/** NOTE: Claude 4.7 and later see up to 2576 px on the long side, earlier models 1568. */
export const ATTACH_EDGES = [1568, 2576] as const;

/** The panel's size on this device, in percent of the browser's own text
 * size: text, buttons and spacing follow it together, as a browser zoom
 * does. `auto` is `PHONE_TEXT_SIZE` on a phone and 100 elsewhere. */
export type TextSize = 'auto' | number;
export const TEXT_SIZES = [
	{ value: 80, label: 'Smallest' },
	{ value: 87.5, label: 'Small' },
	{ value: 100, label: 'Normal' },
	{ value: 112.5, label: 'Large' },
	{ value: 125, label: 'Largest' }
] as const;
/** NOTE: native phone apps set body text at 14 sp; a page's 16 px reads a size too big next to them. */
export const PHONE_TEXT_SIZE = 87.5;
/** A screen whose short side is under this many CSS pixels is a phone. */
const PHONE_SHORT_SIDE = 600;
const isTextSize = (x: unknown): x is number =>
	typeof x === 'number' && TEXT_SIZES.some((s) => s.value === x);

/** A kept volume; 1 for none and for what is none. */
const volumeOf = (kept: string | null): number => {
	const volume = Number(kept);
	return volume > 0 && volume <= 1 ? volume : 1;
};

export type Template = { name: string; text: string };

/** Vim keys in the composer: `auto` is on with a mouse or trackpad, off on touch. */
export type VimMode = 'auto' | 'on' | 'off';

/** Line numbers in the composer: `auto` is relative (the current line
 * absolute, as Neovim's number + relativenumber) when vim is on, else none. */
export type Numbers = 'auto' | 'off' | 'absolute' | 'relative';
/** How the composer's editor looks and behaves, beyond vim. */
export type EditorLook = {
	numbers: Numbers;
	/** Headings, emphasis, code and links set apart as you type. */
	markdown: boolean;
	/** Long lines wrap (off: they scroll sideways, as `nowrap`). */
	wrap: boolean;
	/** A path being typed is completed from the session's machine. */
	paths: boolean;
	/** With vim keys: `,` then two characters jumps to a match (hop.nvim). */
	hop: boolean;
	/** The label keys of the jump, nearest match first. */
	hopKeys: string;
	/** Yanks and deletes go to the system clipboard. */
	clipboard: boolean;
	/** What a bare `p` pastes: the clipboard (the browser may ask), or the
	 * register (the browser's own paste keys read the clipboard without asking). */
	paste: 'clipboard' | 'register';
};
export const isVimMode = (x: unknown): x is VimMode => x === 'auto' || x === 'on' || x === 'off';
/** The shared setting behind each part of the composer's look. */
const EDITOR_SETTING: Record<keyof EditorLook, string> = {
	numbers: 'composer.numbers',
	markdown: 'composer.markdown',
	wrap: 'composer.wrap',
	paths: 'composer.paths',
	hop: 'composer.hop',
	hopKeys: 'composer.hop_keys',
	clipboard: 'composer.clipboard',
	paste: 'composer.paste'
};

/** What the start sheet picked last; empty strings are the host's defaults. */
export type StartChoice = { host: string; model: string; mode: string; effort: string };

/** The text size a framed report shows; the report's own switch sets it. */
export type ReportSize = 'small' | 'normal' | 'big';
export const REPORT_SIZES: readonly ReportSize[] = ['small', 'normal', 'big'];
export const isReportSize = (x: unknown): x is ReportSize =>
	typeof x === 'string' && (REPORT_SIZES as readonly string[]).includes(x);

export type GraphColour = 'kind' | 'project' | 'age' | 'links' | 'recalls' | 'cluster';
export type GraphSize = 'recalls' | 'links' | 'same';
export type GraphLayout = 'force' | 'clusters' | 'timeline';
export type GraphPhysics = { repulsion: number; distance: number; gravity: number };
/** How the growth over time plays: how long one run takes, whether it
 * starts over, whether what is new is lit for a moment. */
export type GraphPlay = {
	seconds: number;
	repeat: boolean;
	fresh: boolean;
	/** What moves evenly: the calendar, or the notes (no still stretches). */
	pace: 'time' | 'notes';
	/** The camera keeps the whole graph in view while it grows. */
	follow: boolean;
	/** The notes appear where they end up; off: the layout moves as they arrive. */
	still: boolean;
};
/** How a film of the growth is made: its title, its picture size
 * (`FILM_SIZES`), its file type ('' is the browser's best), what it says. */
export type GraphFilm = {
	title: string;
	size: 'hd' | 'full' | 'square' | 'tall';
	kind: '' | 'mp4' | 'webm';
	date: boolean;
	counts: boolean;
	titles: boolean;
};
export type GraphBackdropKind = 'plain' | 'dots' | 'grid' | 'glow' | 'stars';
/** What is behind the graph, and how strongly (0 to 1). */
export type GraphBackdrop = { kind: GraphBackdropKind; strength: number };
/** What of the graph's structure is drawn over it: the links that hold it
 * together, its best connected notes (how many), its clusters. */
export type GraphStructure = { skeleton: boolean; hubs: number; clusters: boolean };
/** How strongly notes, links and titles are drawn, each a factor of the usual. */
export type GraphMarks = { nodes: number; links: number; labels: number };
/** How the note graph is drawn, not what it is filtered to. */
export type GraphLook = {
	view: '2d' | '3d';
	colour: GraphColour;
	size: GraphSize;
	layout: GraphLayout;
	physics: GraphPhysics;
	play: GraphPlay;
	backdrop: GraphBackdrop;
	structure: GraphStructure;
	marks: GraphMarks;
	film: GraphFilm;
};
/** The parts of the look that are no shared setting yet, as they start. */
export const GRAPH_OWN: Pick<GraphLook, 'play' | 'backdrop' | 'structure' | 'marks' | 'film'> = {
	play: { seconds: 8, repeat: false, fresh: true, pace: 'time', follow: true, still: true },
	film: { title: '', size: 'full', kind: '', date: true, counts: true, titles: true },
	backdrop: { kind: 'plain', strength: 0.5 },
	structure: { skeleton: false, hubs: 0, clusters: false },
	marks: { nodes: 1, links: 1, labels: 1 }
};
const GRAPH_OWN_KEY = 'ccdash.graph.own';
const GRAPH_SHARED = ['view', 'colour', 'size', 'layout', 'physics'] as const;

/** The wallpaper colours in use: kept, so the theme is there before the
 * hub answers and when no machine reports. */
export type Followed = { host: string; palette: Palette };

function load<T>(key: string, fallback: T): T {
	if (!browser) return fallback;
	try {
		const raw = localStorage.getItem(key);
		return raw ? (JSON.parse(raw) as T) : fallback;
	} catch {
		return fallback;
	}
}

const schemeOf = (id: string | null) => (isScheme(id) ? id : 'neutral');

class Prefs {
	#applied: string[] = [];
	theme = $state<Theme>(browser ? ((localStorage.getItem(THEME_KEY) as Theme) ?? 'auto') : 'auto');
	scheme = $state<string>(schemeOf(browser ? localStorage.getItem(SCHEME_KEY) : null));
	/** The machine the wallpaper scheme follows; empty, the first that reports. */
	wallHost = $state<string>(browser ? (localStorage.getItem(WALL_HOST_KEY) ?? '') : '');
	followed = $state.raw<Followed | null>(load<Followed | null>(PALETTE_KEY, null));
	textSize = $state<TextSize>(
		((stored) => (isTextSize(stored) ? stored : 'auto'))(load<unknown>(TEXT_SIZE_KEY, 'auto'))
	);
	/** The machine that puts dictation into words; empty picks the session's
	 * host, else the first connected one that can. */
	dictationHost = $state<string>(browser ? (localStorage.getItem(DICTATION_HOST_KEY) ?? '') : '');
	/** The composer's formatting bar (the Aa button). */
	formatBar = $state<boolean>(browser && localStorage.getItem(FORMAT_BAR_KEY) === 'on');
	/** How much moves; `motion.level` says what applies. */
	motion = $state<Motion>(browser ? motionOf(localStorage.getItem(MOTION_KEY)) : 'normal');
	/** Long lines of a code block wrap instead of scrolling sideways. */
	codeWrap = $state<boolean>(browser && localStorage.getItem(CODE_WRAP_KEY) === 'on');
	/** How loud the players play, above 0 up to 1. */
	volume = $state<number>(browser ? volumeOf(localStorage.getItem(VOLUME_KEY)) : 1);
	/** The machine whose editor "Edit in the editor" opens; empty picks the
	 * session's host, else the first connected one that can. */
	editHost = $state<string>(browser ? (localStorage.getItem(EDIT_HOST_KEY) ?? '') : '');
	start = $state<StartChoice>({
		host: '',
		model: '',
		mode: '',
		effort: '',
		...load<Partial<StartChoice>>(START_KEY, {})
	});
	/** Reports in the panel's frame have no storage of their own (an opaque
	 * origin), so the pick made in one report is kept here for all. */
	reportSize = $state<ReportSize>(
		browser && isReportSize(localStorage.getItem(REPORT_SIZE_KEY))
			? (localStorage.getItem(REPORT_SIZE_KEY) as ReportSize)
			: 'normal'
	);

	/** Takes what another tab set: a setting holds in all of them at once. */
	take(key: string | null) {
		const get = (key: string) => localStorage.getItem(key) ?? '';
		if (key === THEME_KEY) this.theme = (get(key) as Theme) || 'auto';
		else if (key === SCHEME_KEY) this.scheme = schemeOf(get(key));
		else if (key === WALL_HOST_KEY) this.wallHost = get(key);
		else if (key === PALETTE_KEY) this.followed = load<Followed | null>(key, null);
		else if (key === MOTION_KEY) this.motion = motionOf(get(key));
		else if (key === CODE_WRAP_KEY) this.codeWrap = get(key) === 'on';
		else if (key === FORMAT_BAR_KEY) this.formatBar = get(key) === 'on';
		else if (key === DICTATION_HOST_KEY) this.dictationHost = get(key);
		else if (key === EDIT_HOST_KEY) this.editHost = get(key);
		else if (key === TEXT_SIZE_KEY) {
			const size = load<unknown>(key, 'auto');
			this.textSize = isTextSize(size) ? size : 'auto';
			this.applyTextSize();
		} else return;
		this.applyTheme();
	}

	setTheme(theme: Theme) {
		this.theme = theme;
		localStorage.setItem(THEME_KEY, theme);
		this.applyTheme();
	}

	applyTheme() {
		if (!browser) return;
		const wanted =
			this.theme === 'dark' ||
			(this.theme === 'auto' && matchMedia('(prefers-color-scheme: dark)').matches);
		const { dark, vars } = resolveScheme(this.scheme, wanted, this.followed?.palette ?? null);
		const root = document.documentElement;
		root.classList.toggle('dark', dark);
		root.style.colorScheme = dark ? 'dark' : 'light';
		root.dataset.scheme = this.scheme;
		for (const name of this.#applied) if (!vars?.[name]) root.style.removeProperty(name);
		for (const [name, value] of Object.entries(vars ?? {})) root.style.setProperty(name, value);
		this.#applied = Object.keys(vars ?? {});
		for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name=theme-color]')) {
			meta.dataset.stock ??= meta.content;
			meta.content = vars?.['--background'] ?? meta.dataset.stock;
		}
	}

	/** The size `auto` stands for on this device. */
	get autoTextSize(): number {
		if (!browser) return 100;
		return Math.min(screen.width, screen.height) < PHONE_SHORT_SIDE ? PHONE_TEXT_SIZE : 100;
	}

	/** The size in use, in percent. */
	get textScale(): number {
		return this.textSize === 'auto' ? this.autoTextSize : this.textSize;
	}

	setTextSize(size: TextSize) {
		this.textSize = size;
		if (size === 'auto') localStorage.removeItem(TEXT_SIZE_KEY);
		else localStorage.setItem(TEXT_SIZE_KEY, JSON.stringify(size));
		this.applyTextSize();
	}

	/** NOTE: every size in the panel is in rem, so the root's font size scales it whole. */
	applyTextSize() {
		if (!browser) return;
		const scale = this.textScale;
		document.documentElement.style.fontSize = scale === 100 ? '' : `${scale}%`;
	}

	setDictationHost(host: string) {
		this.dictationHost = host;
		if (host) localStorage.setItem(DICTATION_HOST_KEY, host);
		else localStorage.removeItem(DICTATION_HOST_KEY);
	}

	setFormatBar(on: boolean) {
		this.formatBar = on;
		localStorage.setItem(FORMAT_BAR_KEY, on ? 'on' : 'off');
	}

	setScheme(scheme: string) {
		this.scheme = scheme;
		localStorage.setItem(SCHEME_KEY, scheme);
		this.applyTheme();
	}

	setReportSize(size: ReportSize) {
		this.reportSize = size;
		if (size === 'normal') localStorage.removeItem(REPORT_SIZE_KEY);
		else localStorage.setItem(REPORT_SIZE_KEY, size);
	}

	setWallHost(host: string, hosts: HostStatus[]) {
		this.wallHost = host;
		localStorage.setItem(WALL_HOST_KEY, host);
		this.takePalettes(hosts);
	}

	/** Takes what the followed machine reports, as the wallpaper changes. A
	 * machine that went quiet keeps its last colours. */
	takePalettes(hosts: HostStatus[]) {
		const host = this.wallHost
			? hosts.find((h) => h.name === this.wallHost && h.palette)
			: hosts.find((h) => h.palette);
		if (!host?.palette) return;
		const next = { host: host.name, palette: host.palette };
		if (JSON.stringify(next) === JSON.stringify(this.followed)) return;
		this.followed = next;
		localStorage.setItem(PALETTE_KEY, JSON.stringify(next));
		if (this.scheme === WALLPAPER) this.applyTheme();
	}

	setVolume(volume: number) {
		this.volume = volume;
		localStorage.setItem(VOLUME_KEY, String(volume));
	}

	setMotion(motion: Motion) {
		this.motion = motion;
		localStorage.setItem(MOTION_KEY, motion);
	}

	setCodeWrap(on: boolean) {
		this.codeWrap = on;
		localStorage.setItem(CODE_WRAP_KEY, on ? 'on' : 'off');
	}

	// What follows is shared between the devices (`settings.svelte.ts`):
	// read from there, written there.

	/** How photos are attached. */
	get attach(): AttachPrefs {
		return {
			resize: shared.get<boolean>('attachments.resize'),
			edge: shared.get<number>('attachments.edge')
		};
	}

	setAttach(changes: Partial<AttachPrefs>) {
		if (changes.resize !== undefined) void shared.set('attachments.resize', changes.resize);
		if (changes.edge !== undefined) void shared.set('attachments.edge', changes.edge);
	}

	get quick(): string[] {
		return shared.get<string[]>('composer.quick_replies');
	}

	setQuick(list: string[]) {
		void shared.set('composer.quick_replies', list.map((s) => s.trim()).filter(Boolean));
	}

	get templates(): Template[] {
		return shared.get<Template[]>('composer.templates');
	}

	setTemplates(list: Template[]) {
		void shared.set(
			'composer.templates',
			list.filter((t) => t.name.trim() && t.text.trim())
		);
	}

	/** Vim keys in the composer. */
	get vim(): VimMode {
		return shared.get<VimMode>('composer.vim');
	}

	setVim(mode: VimMode) {
		void shared.set('composer.vim', mode);
	}

	get vimrc(): string {
		return shared.get<string>('composer.vimrc');
	}

	setVimrc(text: string) {
		void shared.set('composer.vimrc', text);
	}

	get editor(): EditorLook {
		return {
			numbers: shared.get<Numbers>('composer.numbers'),
			markdown: shared.get<boolean>('composer.markdown'),
			wrap: shared.get<boolean>('composer.wrap'),
			paths: shared.get<boolean>('composer.paths'),
			hop: shared.get<boolean>('composer.hop'),
			hopKeys: shared.get<string>('composer.hop_keys'),
			clipboard: shared.get<boolean>('composer.clipboard'),
			paste: shared.get<EditorLook['paste']>('composer.paste')
		};
	}

	setEditor(changes: Partial<EditorLook>) {
		for (const [field, value] of Object.entries(changes))
			void shared.set(EDITOR_SETTING[field as keyof EditorLook], value);
	}

	/** The line numbers the composer shows on this device. */
	get numbers(): Exclude<Numbers, 'auto'> {
		if (this.editor.numbers !== 'auto') return this.editor.numbers;
		return this.vimOn ? 'relative' : 'off';
	}

	setEditHost(host: string) {
		this.editHost = host;
		if (host) localStorage.setItem(EDIT_HOST_KEY, host);
		else localStorage.removeItem(EDIT_HOST_KEY);
	}

	/** Whether the composer uses vim keys on this device. */
	get vimOn(): boolean {
		if (this.vim !== 'auto') return this.vim === 'on';
		return browser && !matchMedia('(pointer: coarse)').matches;
	}

	/** A light grid behind the project pages. */
	get grid(): boolean {
		return shared.get<boolean>('appearance.grid');
	}

	setGrid(on: boolean) {
		void shared.set('appearance.grid', on);
	}

	/** The graph's look as this device keeps it: the parts that are no
	 * shared setting yet, and all of it where the device's key may not set
	 * settings (a look is no one else's business, so it is not refused). */
	#graphOwn = $state.raw<Partial<GraphLook>>(load<Partial<GraphLook>>(GRAPH_OWN_KEY, {}));

	/** How the note graph is drawn. */
	get graph(): GraphLook {
		const own = this.#graphOwn;
		// NOTE: the device's own value of a shared part counts only while it cannot set the shared one
		const mine = access.can('settings:write') ? {} : own;
		return {
			view: mine.view ?? shared.get<GraphLook['view']>('graph.view'),
			colour: mine.colour ?? shared.get<GraphColour>('graph.colour'),
			size: mine.size ?? shared.get<GraphSize>('graph.size'),
			layout: mine.layout ?? shared.get<GraphLayout>('graph.layout'),
			physics: mine.physics ?? shared.get<GraphPhysics>('graph.physics'),
			// NOTE: part by part, so a look kept before a part gained a field has the field
			play: { ...GRAPH_OWN.play, ...own.play },
			backdrop: { ...GRAPH_OWN.backdrop, ...own.backdrop },
			structure: { ...GRAPH_OWN.structure, ...own.structure },
			marks: { ...GRAPH_OWN.marks, ...own.marks },
			film: { ...GRAPH_OWN.film, ...own.film }
		};
	}

	#keepGraph(own: Partial<GraphLook>) {
		this.#graphOwn = own;
		if (browser) localStorage.setItem(GRAPH_OWN_KEY, JSON.stringify(own));
	}

	/** The graph's display back to its defaults, in the view it is in. */
	resetGraph() {
		const { view, play, film } = this.#graphOwn;
		this.#keepGraph({ ...(view && { view }), ...(play && { play }), ...(film && { film }) });
		if (!access.can('settings:write')) return;
		for (const key of ['graph.colour', 'graph.size', 'graph.layout', 'graph.physics'])
			void shared.reset(key);
	}

	setGraph(changes: Partial<GraphLook>) {
		const own = { ...this.#graphOwn };
		const everywhere = access.can('settings:write');
		for (const [field, value] of Object.entries(changes)) {
			const isShared = (GRAPH_SHARED as readonly string[]).includes(field);
			if (!isShared || !everywhere) Object.assign(own, { [field]: value });
			// NOTE: the sliders change the physics many times in a second
			else if (field === 'physics') shared.setSoon('graph.physics', value);
			else void shared.set(`graph.${field}`, value);
		}
		this.#keepGraph(own);
	}

	setStart(choice: StartChoice) {
		this.start = choice;
		localStorage.setItem(START_KEY, JSON.stringify(choice));
	}

	/** This device's copy of the draft `key`. */
	draft(key: string): Kept {
		if (!browser) return { text: '', hub: null };
		return {
			text: localStorage.getItem(DRAFT_KEY + key) ?? '',
			hub: localStorage.getItem(DRAFT_HUB_KEY + key)
		};
	}

	setDraft(key: string, { text, hub }: Kept) {
		if (text) localStorage.setItem(DRAFT_KEY + key, text);
		else localStorage.removeItem(DRAFT_KEY + key);
		// NOTE: noted while empty too: a copy without it is an old one
		if (hub !== null && (text || hub)) localStorage.setItem(DRAFT_HUB_KEY + key, hub);
		else localStorage.removeItem(DRAFT_HUB_KEY + key);
	}
}

export const prefs = new Prefs();
// NOTE: before the first render, so the page never draws at the wrong size
prefs.applyTextSize();
if (browser) addEventListener('storage', (e) => prefs.take(e.key));
