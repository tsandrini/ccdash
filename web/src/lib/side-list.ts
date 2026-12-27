// The session list of the pane apart from where its rows come from: what
// a row is, whose turn sorts how, and the three ways the list is laid out.

import type { ProjectCount } from './api/types';
import { folded, hasWords } from './match.ts';

/** Whose turn it is; `rest` when nobody's is. */
export type Turn = 'permission' | 'your_turn' | 'working' | 'rest';

/** What runs under a session: a subagent, or a session it started. */
export type Kid = {
	id: string;
	title: string;
	/** A subagent: it lives in the session, and has no page of its own. */
	agent: boolean;
	/** The session it is, or a subagent is of. */
	session: string;
	/** How many it is under, below the session: 0 for one of its own. */
	depth: number;
	/** `rest` once it is done. */
	turn: Turn;
	/** What it does right now, or came back with. */
	line: string;
	/** It is there: a session has a process, a subagent works. */
	running: boolean;
	/** Since when it is in its state. */
	since: number;
	started: number;
	/** When it was done; null while it goes. */
	ended: number | null;
	/** Tools it has used. */
	tools: number;
	href: string;
};

export type SideRow = {
	id: string;
	href: string;
	title: string;
	workspace: string | null;
	project: string | null;
	host: string;
	turn: Turn;
	/** A process runs it. */
	running: boolean;
	/** When you last wrote to it: the order of the list. */
	touched: number;
	/** Since when it is in its state. */
	since: number;
	/** What it does, asks or said last. */
	line: string;
	/** How full its context is, in percent. */
	ctx: number | null;
	private: boolean;
	kids: Kid[];
	/** The session that started it, when that has no row of its own here. */
	parent: string | null;
};

/**
 * What still goes of what runs under a session.
 *
 * @param kids - The tree, each before what is under it.
 * @returns Those at work or waiting for you, and the ones that are done but
 *   have such a one under them.
 */
export function going(kids: Kid[]): Kid[] {
	return kids.filter((k, i) => {
		if (k.turn !== 'rest') return true;
		for (let j = i + 1; j < kids.length && kids[j].depth > k.depth; j++)
			if (kids[j].turn !== 'rest') return true;
		return false;
	});
}

/**
 * Sorts sessions into those with a row of their own and what is under them.
 *
 * @param all - The sessions.
 * @param above - The session one was started by, if that is among them.
 * @param listed - Those that may have a row of their own.
 * @returns `tops`, with a row each, and what is `under` a session by its
 *   id: whatever has one that is listed above it, however far up. A session
 *   that is listed is always in one of the two.
 */
export function nest<T extends { id: string }>(
	all: T[],
	above: (s: T) => T | undefined,
	listed: ReadonlySet<T>
): { tops: T[]; under: Map<string, T[]> } {
	const nested = (s: T): boolean => {
		const passed = new Set([s.id]);
		for (let up = above(s); up && !passed.has(up.id); up = above(up)) {
			if (listed.has(up)) return true;
			passed.add(up.id);
		}
		return false;
	};
	const tops: T[] = [];
	const under = new Map<string, T[]>();
	for (const s of all) {
		const up = above(s);
		if (up && nested(s)) under.set(up.id, [...(under.get(up.id) ?? []), s]);
		else if (listed.has(s)) tops.push(s);
	}
	return { tops, under };
}

/**
 * What runs under a session without the sessions that were done before a
 * time: they are of an earlier prompt. The hub forgets subagents by itself.
 *
 * @param kids - What runs under the session, each before what is under it.
 * @param at - The time, that of the last prompt.
 * @param idle - Keep one a process still runs.
 * @returns The rest, and whatever has such a one under it.
 */
export function since(kids: Kid[], at: number, idle = false): Kid[] {
	const kept = (k: Kid) =>
		k.agent || k.turn !== 'rest' || (idle && k.running) || (k.ended ?? k.since) >= at;
	return kids.filter((k, i) => {
		if (kept(k)) return true;
		for (let j = i + 1; j < kids.length && kids[j].depth > k.depth; j++)
			if (kept(kids[j])) return true;
		return false;
	});
}

/**
 * Follows a chain to its end.
 *
 * @param s - Where it starts.
 * @param next - The one after, if there is one.
 * @returns The last one; of a circle, the one before it closes.
 */
export function last<T extends { id: string }>(s: T, next: (s: T) => T | undefined): T {
	const passed = new Set([s.id]);
	for (let to = next(s); to && !passed.has(to.id); to = next(to)) {
		passed.add(to.id);
		s = to;
	}
	return s;
}

/** A row as something under another one. */
const asKid = (r: SideRow, depth: number): Kid[] => [
	{
		id: r.id,
		title: r.title,
		agent: false,
		session: r.id,
		depth,
		turn: r.turn,
		line: r.line,
		since: r.since,
		running: r.running,
		started: r.touched,
		ended: r.turn === 'rest' ? r.since : null,
		tools: 0,
		href: r.href
	},
	...r.kids.map((k) => ({ ...k, depth: k.depth + depth + 1 }))
];

/**
 * Puts what still runs under an earlier session: the one that started it
 * ended before it.
 *
 * @param rows - The rows of the open sessions.
 * @param past - Those of the earlier ones.
 * @returns All rows, without the ones that are now under another.
 */
export function adopt(rows: SideRow[], past: SideRow[]): SideRow[] {
	const ids = new Set(past.map((r) => r.id));
	const orphans = new Map<string, SideRow[]>();
	const own = rows.filter((r) => {
		if (!r.parent || !ids.has(r.parent)) return true;
		orphans.set(r.parent, [...(orphans.get(r.parent) ?? []), r]);
		return false;
	});
	return [
		...own,
		...past.map((r) => {
			const kids = orphans.get(r.id);
			return kids ? { ...r, kids: kids.flatMap((k) => asKid(k, 0)) } : r;
		})
	];
}

type Placed = { workspace: string | null; project: string | null };

/** `workspace/project` as the hub counts them, `-` outside of all. A dot
 * directory is no project: its sessions are the workspace's own. */
export const projectKey = ({ workspace, project }: Placed): string =>
	workspace ? `${workspace}/${project?.startsWith('.') ? '' : (project ?? '')}` : '-';

/** A row with weight: a process runs it or something under it, or it has
 * something for you. */
export const active = (r: SideRow): boolean =>
	r.running || r.turn !== 'rest' || r.kids.some((k) => k.running || k.turn !== 'rest');

const byId = (a: { id: string }, b: { id: string }) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);

/** The one you wrote to last comes first, whatever Claude did since. */
export const byTouch = (a: SideRow, b: SideRow): number => b.touched - a.touched || byId(a, b);

const RANK: Record<Turn, number> = { permission: 0, your_turn: 1, working: 2, rest: 3 };

/** What a row wants of you, what runs under it included. */
const wanted = (r: SideRow): number =>
	r.kids.some((k) => k.turn === 'permission') ? 0 : RANK[r.turn];

/**
 * The rows a search finds by what they show.
 *
 * @param r - The row.
 * @param words - The search's words (`searchWords`); none matches all.
 * @returns Whether its title, its place or what runs under it has them all.
 */
export const matches = (r: SideRow, words: readonly string[]): boolean =>
	hasWords(
		folded([r.title, r.workspace, r.project, ...r.kids.map((k) => k.title)].join('\n')),
		words
	);

/** The rows in one state, for the counters: a session, or one under it. */
export const inTurn = (r: SideRow, turn: Turn): boolean =>
	r.turn === turn || r.kids.some((k) => k.turn === turn);

/** How many sessions and subagents are in a state. */
export const countTurn = (rows: SideRow[], turn: Turn): number =>
	rows.reduce(
		(n, r) => n + Number(r.turn === turn) + r.kids.filter((k) => k.turn === turn).length,
		0
	);

export type Project = {
	key: string;
	workspace: string | null;
	/** Null for the workspace itself. */
	project: string | null;
	/** Sessions with weight, then those at rest. */
	on: SideRow[];
	off: SideRow[];
	/** When you last wrote to one of them; when none was read, the hub's word for it. */
	touched: number;
	/** Earlier sessions the hub has and the list has not read. */
	unread: number;
};

/**
 * The rows by project, the one you wrote to last first.
 *
 * @param rows - The rows, in any order.
 * @param counts - The hub's count of earlier sessions per project, which
 *   also has the projects none of whose rows was read.
 * @param read - The earlier sessions read, those that are open included.
 * @returns The projects with their rows in the list's order.
 */
export function byProject(rows: SideRow[], counts: ProjectCount[], read: Placed[]): Project[] {
	const all = new Map<string, Project>();
	const of = (at: Placed): Project => {
		const key = projectKey(at);
		let p = all.get(key);
		if (!p) {
			const project = key.slice((at.workspace?.length ?? 0) + 1) || null;
			p = { key, workspace: at.workspace, project, on: [], off: [], touched: 0, unread: 0 };
			all.set(key, p);
		}
		return p;
	};
	for (const r of [...rows].sort(byTouch)) {
		const p = of(r);
		(active(r) ? p.on : p.off).push(r);
		p.touched = Math.max(p.touched, r.touched);
	}
	for (const c of counts) {
		const p = of(c);
		p.unread += c.count;
		if (!p.on.length && !p.off.length) p.touched = Math.max(p.touched, c.prompted_at);
	}
	for (const s of read) {
		const p = all.get(projectKey(s));
		if (p) p.unread = Math.max(0, p.unread - 1);
	}
	return [...all.values()]
		.filter((p) => p.on.length || p.off.length || p.unread)
		.sort((a, b) => b.touched - a.touched || (a.key < b.key ? -1 : 1));
}

export type Part = { name: string; rows: SideRow[] };

/**
 * The rows by time: those with weight first, then the days and months.
 *
 * @param rows - The rows, in any order.
 * @param now - The time now (ms).
 * @returns The parts that have rows.
 */
export function byTime(rows: SideRow[], now: number): Part[] {
	const sorted = [...rows].sort(byTouch);
	const on = sorted.filter(active);
	const parts: Part[] = on.length ? [{ name: 'Running', rows: on }] : [];
	for (const r of sorted) {
		if (active(r)) continue;
		const name = when(r.touched, now);
		const last = parts.at(-1);
		if (last?.name === name) last.rows.push(r);
		else parts.push({ name, rows: [r] });
	}
	return parts;
}

/**
 * The rows by what they want of you.
 *
 * @param rows - The rows, in any order.
 * @returns Needs you (permission first, then who waits the longest),
 *   working, and the rest; the parts that have rows.
 */
export function byAttention(rows: SideRow[]): Part[] {
	const [needs, working, open, off]: Part[] = ['Needs you', 'Working', 'Open', 'Not running'].map(
		(name) => ({ name, rows: [] })
	);
	for (const r of [...rows].sort(byTouch)) {
		const part =
			wanted(r) <= RANK.your_turn ? needs : inTurn(r, 'working') ? working : r.running ? open : off;
		part.rows.push(r);
	}
	needs.rows.sort((a, b) => wanted(a) - wanted(b) || a.since - b.since || byId(a, b));
	return [needs, working, open, off].filter((p) => p.rows.length);
}

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

/** How long ago in one unit: `now`, `5m`, `3h`, `2d`, `6w`. */
export function ago(ms: number): string {
	if (ms < MIN) return 'now';
	if (ms < HOUR) return `${Math.floor(ms / MIN)}m`;
	if (ms < DAY) return `${Math.floor(ms / HOUR)}h`;
	return ms < 14 * DAY ? `${Math.floor(ms / DAY)}d` : `${Math.floor(ms / (7 * DAY))}w`;
}

const month = new Intl.DateTimeFormat('en', { month: 'long' });
const monthYear = new Intl.DateTimeFormat('en', { month: 'long', year: 'numeric' });

/** The day, week or month a time is listed under. */
export function when(at: number, now: number): string {
	const today = new Date(now);
	const day = (back: number) =>
		new Date(today.getFullYear(), today.getMonth(), today.getDate() - back).getTime();
	if (at >= day(0)) return 'Today';
	if (at >= day(1)) return 'Yesterday';
	if (at >= day(6)) return 'This week';
	const then = new Date(at);
	const name = then.getFullYear() === today.getFullYear() ? month : monthYear;
	return name === month && then.getMonth() === today.getMonth()
		? 'Earlier this month'
		: name.format(then);
}

/**
 * A match in a conversation cut to where it is, for a line that shows only
 * its start.
 *
 * @param parts - The snippet in pieces, odd ones matched (`marks`).
 * @returns The pieces with the text before the first match cut to its end.
 */
export function fromMatch(parts: string[]): string[] {
	const [before = '', ...rest] = parts.map((p) => p.replace(/\s+/g, ' '));
	const words = before.trimEnd().split(' ');
	const space = /\s$/.test(before) ? ' ' : '';
	return [words.length > 3 ? `…${words.slice(-2).join(' ')}${space}` : before, ...rest];
}
