// The Dock: what stands beside the chat, by what the session is about right
// now. Its modules each say why they matter and how much; the one that
// matters most is shown until you pick another.

import type { Component } from 'svelte';
import { browser } from '$app/env';
import ActivityIcon from '@lucide/svelte/icons/activity';
import BookOpenIcon from '@lucide/svelte/icons/book-open';
import BotIcon from '@lucide/svelte/icons/bot';
import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
import FilesIcon from '@lucide/svelte/icons/images';
import InfoIcon from '@lucide/svelte/icons/info';
import ListChecksIcon from '@lucide/svelte/icons/list-checks';
import PlayIcon from '@lucide/svelte/icons/play';
import ScrollTextIcon from '@lucide/svelte/icons/scroll-text';
import SearchIcon from '@lucide/svelte/icons/search';
import SquareTerminalIcon from '@lucide/svelte/icons/square-terminal';
import TerminalIcon from '@lucide/svelte/icons/terminal';
import type { Attachment, Item, Session } from './api/types';
import type { Convo } from './components/session/convo.svelte';
import { fmtDuration, plural } from './format';
import type { Handed } from './handed.svelte';
import type { Tool } from './outcome';
import { seenIn } from './seen';
import type { Kid } from './side-list';
import type { Copy } from './worktrees';

export type Kind =
	| 'step'
	| 'find'
	| 'commands'
	| 'agents'
	| 'running'
	| 'changes'
	| 'tasks'
	| 'files'
	| 'notes'
	| 'terminal'
	| 'ran'
	| 'about';

export type Module = {
	kind: Kind;
	title: string;
	/** Now, in a few words: "3 at work", "14 files". */
	now: string;
	/** Why it is shown. */
	why: string;
	/** 0 to 100; from 40 on the Dock opens for it by itself. */
	weight: number;
	icon: Component;
	/** For the icon's badge. */
	count?: number;
};

export const ICONS: Record<Kind, Component> = {
	step: ScrollTextIcon,
	find: SearchIcon,
	commands: PlayIcon,
	agents: BotIcon,
	running: ActivityIcon,
	changes: FolderGitIcon,
	tasks: ListChecksIcon,
	files: FilesIcon,
	notes: BookOpenIcon,
	terminal: SquareTerminalIcon,
	ran: TerminalIcon,
	about: InfoIcon
};
export const OPENS_AT = 40;
/** The buttons in the order they stand in: each keeps its place, and what is
 * there for a while only comes last, so nothing moves when it comes and goes. */
const STANDS = {
	changes: 'always',
	files: 'always',
	terminal: 'always',
	ran: 'always',
	about: 'always',
	agents: 'for now',
	tasks: 'for now',
	notes: 'for now',
	commands: 'for now',
	running: 'for now',
	find: 'for now',
	step: 'for now'
} satisfies Record<Kind, 'always' | 'for now'>;
/** The modules as the dock's buttons: those always there, and those of the moment. */
export const inPlace = (all: Module[]): Module[][] =>
	['always', 'for now'].map((when) =>
		Object.entries(STANDS).flatMap(([kind, stands]) =>
			stands === when ? all.filter((x) => x.kind === kind) : []
		)
	);

export type NoteSeen = { slug: string; how: 'found' | 'read' | 'wrote'; title: string };
const WROTE = /(issue_add|issue_update|remember|doc_write|progress)$/;

/** The notes the session looked at or wrote since your last prompts. */
export function notesOf(items: Item[]): NoteSeen[] {
	// eslint-disable-next-line svelte/prefer-svelte-reactivity
	const out = new Map<string, NoteSeen>();
	for (const i of items) {
		if (i.kind !== 'tool' || !i.name.includes('ccdash')) continue;
		const text = i.output ?? '';
		if (i.name.endsWith('recall')) {
			for (const m of text.matchAll(/^- \*\*(.+?)\*\* `([a-z0-9._-]+)`/gm))
				if (!out.has(m[2])) out.set(m[2], { slug: m[2], how: 'found', title: m[1] });
			const one = text.match(/^# (.+?) \(`([a-z0-9._-]+)`\)/);
			if (one) out.set(one[2], { slug: one[2], how: 'read', title: one[1] });
		} else if (WROTE.test(i.name)) {
			const slug = text.match(/`([a-z0-9][a-z0-9._-]*--?[a-z0-9._-]+)`/)?.[1];
			if (slug) out.set(slug, { slug, how: 'wrote', title: i.summary || slug });
		}
	}
	return [...out.values()].sort(
		(a, b) => 'wrote read found'.indexOf(a.how) - 'wrote read found'.indexOf(b.how)
	);
}

/** How long the same command took before, to say how far this one is. */
export function usually(convo: Convo, s: Session): number | null {
	const run = s.tool;
	if (!run) return null;
	const same = convo.exchanges
		.flatMap((e) => e.items)
		.filter(
			(i): i is Tool =>
				i.kind === 'tool' &&
				i.ok &&
				i.name === run.name &&
				i.summary === run.summary &&
				(i.ms ?? 0) > 1000
		);
	const took = same.map((i) => i.ms!).sort((a, b) => a - b);
	return took.length ? took[Math.floor(took.length / 2)] : null;
}

const MINUTE = 60_000;

/** Everything the Dock can show now, the most relevant first. */
export function modules(
	s: Session,
	convo: Convo,
	kids: Kid[],
	worktrees: Copy[],
	picked: { step: Tool | null; find: number | null },
	now: number,
	shells: boolean,
	list: Handed | null,
	files: Attachment[]
): Module[] {
	const out: Module[] = [];
	const add = (
		kind: Kind,
		title: string,
		says: string,
		why: string,
		weight: number,
		count?: number
	) => out.push({ kind, title, now: says, why, weight, count, icon: ICONS[kind] });
	const busy = s.activity === 'working' || s.activity === 'permission';
	const recent = convo.exchanges.slice(-2).flatMap((e) => e.items);

	if (picked.step) add('step', 'Output', '', 'You opened it', 100);
	if (picked.find !== null) add('find', 'Found', plural(picked.find, 'place'), 'You searched', 99);
	const left = list?.left.length ?? 0;
	const failed = list?.failed;
	const running = list?.current?.state === 'running';
	const yours = () =>
		add(
			shells ? 'terminal' : 'commands',
			'Commands for you',
			failed
				? `one failed, ${left} left`
				: running
					? 'one runs'
					: `${left} of ${list!.steps.length} left`,
			failed
				? 'A command you ran failed'
				: list!.old
					? 'Claude left them in an earlier answer'
					: 'Claude left them in its answer',
			(busy && !running) || list!.old ? 32 : 90,
			left
		);
	if (left) yours();
	const going = kids.filter((k) => k.turn !== 'rest');
	if (kids.length)
		add(
			'agents',
			'Agents',
			going.length ? `${going.length} of ${kids.length} at work` : `${kids.length} done`,
			going.length ? 'They work for this session now' : 'They worked since your prompt',
			going.length ? 80 + Math.min(8, going.length) : 42,
			going.length || kids.length
		);
	const ran = s.tool ? now - s.tool.started_at : 0;
	// NOTE: one that waits for your permission does not run
	if (s.activity === 'working' && s.tool?.name === 'Bash' && ran > 8000)
		add(
			'running',
			'Running',
			fmtDuration(ran),
			'It takes a while',
			60 + Math.min(25, (ran / MINUTE) * 5)
		);
	const changed = worktrees.reduce((n, w) => n + w.changed + w.untracked, 0);
	if (worktrees.length) {
		const at = Math.max(...worktrees.map((w) => w.changed_at ?? 0));
		const fresh = now - at < 10 * MINUTE;
		add(
			'changes',
			'Worktree',
			changed ? plural(changed, 'file') : 'nothing uncommitted',
			fresh && changed
				? 'Files changed a moment ago'
				: `In ${worktrees
						.map((w) => w.name)
						.slice(0, 2)
						.join(', ')}`,
			changed ? (fresh ? 72 : 48) : 20,
			changed || undefined
		);
	}
	const showed = recent.findLast((i) => i.kind === 'shown');
	const pictures = recent.flatMap((i) => (i.kind === 'tool' ? seenIn([i]) : []));
	const own = files.filter((f) => f.source !== 'seen').length;
	if (showed || pictures.length || files.length)
		add(
			'files',
			'Files',
			own ? plural(own, 'file') : plural(pictures.length || files.length, 'picture'),
			showed?.kind === 'shown'
				? `Claude showed you ${showed.name}`
				: pictures.length
					? 'Claude looked at pictures'
					: 'What was sent and shown here',
			showed ? 76 : pictures.length ? 46 : 22,
			own || undefined
		);
	const notes = notesOf(recent);
	if (notes.length)
		add(
			'notes',
			'Notes',
			plural(notes.length, 'note'),
			'Read or written since your last prompts',
			notes.some((n) => n.how === 'wrote') ? 44 : 34,
			notes.length
		);
	const done = s.tasks.filter((t) => t.status === 'completed').length;
	if (s.tasks.length)
		add(
			'tasks',
			'Tasks',
			`${done} of ${s.tasks.length} done`,
			'Claude works through a list',
			busy ? 50 : 30,
			s.tasks.length - done || undefined
		);
	if (shells && !left)
		add('terminal', 'Terminal', `on ${s.host}`, 'A shell where the session works', 12);
	add('ran', 'Everything it ran', '', 'Every command with its output', 10);
	add('about', 'About', '', 'Numbers, files and where it runs', 5);
	if (s.activity === 'gone')
		for (const x of out) if (x.weight < 95) x.weight = Math.min(x.weight, OPENS_AT - 1);
	return out.sort((a, b) => b.weight - a.weight);
}

/** What you did with the Dock of the session on the page. */
/** The dock of a session as you left it. */
type Left = {
	/** Opened or closed by you; null leaves it to what there is to show. */
	open: boolean | null;
	/** The one you picked, until you let it follow again. */
	pinned: Kind | null;
	/** It has the whole page, the chat waits behind it. */
	wide: boolean;
};
const KEY = 'ccdash.dock';
/** Sessions whose dock is remembered; the longest untouched go first. */
const KEPT = 40;
const FRESH: Left = { open: null, pinned: null, wide: false };

function kept(): Record<string, Left & { at: number }> {
	try {
		return JSON.parse((browser && localStorage.getItem(KEY)) || '{}') ?? {};
	} catch {
		return {};
	}
}

class DockState {
	session = $state('');
	#now = $state<Left>({ ...FRESH });
	/** Opened here and now: what lies over the chat never comes back by itself. */
	drawn = $state(false);
	/** Goes up each time something is asked for by name. */
	asked = $state(0);
	/** What is in view there now: the chat does not say it a second time. */
	shown = $state<Kind[]>([]);
	/** The step whose output is shown. */
	step = $state<Tool | null>(null);

	get open() {
		return this.#now.open;
	}
	set open(open) {
		this.#put({ open });
	}
	get pinned() {
		return this.#now.pinned;
	}
	set pinned(pinned) {
		this.#put({ pinned });
	}
	get wide() {
		return this.#now.wide;
	}
	set wide(wide) {
		this.#put({ wide });
	}

	/**
	 * Comes to a session: its dock is as you left it on this device. One that
	 * follows goes on following, so it shows what matters now.
	 *
	 * @param session - The session's id.
	 * @param chat - The chat has to be in view: where the dock lies `over` it
	 *   or it `asks`, a module that had the page has it no more.
	 */
	enter(session: string, chat: { over: boolean; asks: boolean }) {
		if (session === this.session) return;
		this.session = session;
		this.step = null;
		this.drawn = false;
		const { open, pinned, wide } = { ...FRESH, ...kept()[session] };
		Object.assign(this.#now, {
			open,
			// NOTE: these two are about what was in the chat at that moment
			pinned: pinned === 'step' || pinned === 'find' ? null : pinned,
			wide: wide && !chat.asks && !chat.over
		});
	}
	show(kind: Kind) {
		this.#put({ pinned: kind, open: true });
		this.asked += 1;
	}
	showStep(step: Tool | null) {
		this.step = step;
		if (step) this.show('step');
		else if (this.pinned === 'step') this.pinned = null;
	}
	follow() {
		this.step = null;
		this.#put({ pinned: null, open: true });
	}

	#put(changes: Partial<Left>) {
		Object.assign(this.#now, changes);
		if (changes.open !== undefined) this.drawn = changes.open === true;
		if (!browser || !this.session) return;
		const all = { ...kept(), [this.session]: { ...this.#now, at: Date.now() } };
		const newest = Object.entries(all).sort(([, a], [, b]) => b.at - a.at);
		localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(newest.slice(0, KEPT))));
	}
}
export const dock = new DockState();
