// What the Now page makes of the hub's data: the sentence it opens with,
// the conversations to go on with and what is still open in each, what to
// clean up, and the last day on a line. Plain functions; the tests are
// beside.

import type { Activity, Lane, MachineReport } from './api/types';

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

/** A conversation left alone this long is one to close. */
export const OLD_MS = 7 * DAY;
/** One without anything left open is worth going on with for this long. */
const FRESH_MS = 3 * DAY;

/** A message sent this long ago that no session took is stuck. */
export const STUCK_MS = 20_000;

const WORDS = ['No', 'One', 'Two', 'Three', 'Four', 'Five', 'Six', 'Seven', 'Eight', 'Nine', 'Ten'];

/** A count at the start of a sentence, or (`low`) inside one. */
const word = (n: number, low = false) => {
	const text = WORDS[n] ?? String(n);
	return low ? text.toLowerCase() : text;
};

/**
 * The sentence the page opens with.
 *
 * @param waiting - How many things wait for the owner.
 * @param working - How many sessions are at work.
 * @returns What waits, then what works.
 *
 * @example
 * headline(2, 1) // ['Two things wait for you,', 'one session is at work.']
 */
export function headline(waiting: number, working: number): [string, string] {
	const at = `${working === 1 ? 'session is' : 'sessions are'} at work.`;
	if (!waiting)
		return working
			? ['Nothing waits for you.', `${word(working)} ${at}`]
			: ['Nothing waits for you.', 'No session is at work.'];
	const things = waiting === 1 ? 'thing waits' : 'things wait';
	return working
		? [`${word(waiting)} ${things} for you,`, `${word(working, true)} ${at}`]
		: [`${word(waiting)} ${things} for you.`, ''];
}

/** A title without the marks around code; the rest of it is as it is. */
export const bare = (title: string) => title.replaceAll('`', '');

/**
 * The first words of a reply that read as a sentence, for one line.
 *
 * @param text - The reply, in markdown.
 * @returns Its first paragraph that is no heading, table, rule or code.
 */
export function opening(text: string | null | undefined): string {
	const parts = (text ?? '').replace(/```[\s\S]*?(```|$)/g, '').split(/\n\s*\n/);
	const first = parts.map((p) => p.trim()).find((p) => p && !/^(#|\||-{3,}|\*{3,})/.test(p));
	return (first ?? '')
		.replace(/`([^`]*)`/g, '$1')
		.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
		.replace(/^\s*([-*+]|\d+\.)\s+/gm, '')
		.replace(/[*~>]/g, '')
		.replace(/\s+/g, ' ')
		.trim();
}

/** A conversation that rests, with what is still open in it. */
export type Thread<S, T> = {
	session: S;
	/** When the owner last wrote to it. */
	touched: number;
	/** A message begun and not sent. */
	draft: string | null;
	/** Worktrees of it that hold work to land. */
	trees: T[];
	/** The slug of the issue it claims. */
	issue: string | null;
};

/** What `threads` is told of a session. */
export type Resting<S, T> = Thread<S, T>;

const loose = (t: Thread<unknown, unknown>) =>
	Boolean(t.draft) || t.trees.length > 0 || t.issue !== null;

/**
 * The resting conversations sorted into those to go on with and those to
 * close.
 *
 * @param all - Every session that rests, with what is open in it.
 * @param now - The time, in milliseconds.
 * @returns `go`: written to lately, or with something left open and not
 *   old yet, the last one first. `old`: nobody wrote to them for a week,
 *   the longest first.
 */
export function threads<S, T>(
	all: Resting<S, T>[],
	now: number
): { go: Thread<S, T>[]; old: Thread<S, T>[] } {
	const sorted = [...all].sort((a, b) => b.touched - a.touched);
	return {
		go: sorted.filter((t) => {
			const age = now - t.touched;
			return age < FRESH_MS || (age < OLD_MS && loose(t));
		}),
		old: sorted.filter((t) => now - t.touched >= OLD_MS).reverse()
	};
}

/** A place a session can be started in. */
export type Spot = { workspace: string; project: string | null };

/**
 * Where the owner worked last, each place once.
 *
 * @param sessions - Sessions with their place and when they were written to.
 * @param most - How many to give at most.
 * @returns The places, the last one first; a session in no workspace has none.
 */
export function spots(
	sessions: { workspace: string | null; project: string | null; touched: number }[],
	most: number
): Spot[] {
	const out: Spot[] = [];
	for (const s of [...sessions].sort((a, b) => b.touched - a.touched)) {
		const { workspace, project } = s;
		if (!workspace) continue;
		if (out.some((o) => o.workspace === workspace && o.project === project)) continue;
		out.push({ workspace, project });
		if (out.length === most) break;
	}
	return out;
}

/** What a session's bar shows; the rest of its time is left blank. */
export const SHOWN: readonly Activity[] = ['working', 'permission', 'your_turn'];

/** A session's last day: where its bar is filled, in percent of the span. */
export type Bar = {
	id: string;
	label: string;
	/** How long Claude worked in it, in milliseconds. */
	worked: number;
	parts: { left: number; width: number; activity: Activity }[];
};

/**
 * The last stretch of time as one bar per session.
 *
 * @param lanes - The sessions' states over time, as the hub keeps them.
 * @param from - Where the span starts, in milliseconds.
 * @param to - Where it ends.
 * @param most - How many bars to give at most.
 * @returns The sessions that worked longest, how many more there are, and
 *   how long Claude worked in all of them.
 */
export function bars(
	lanes: Pick<Lane, 'id' | 'label' | 'segments'>[],
	from: number,
	to: number,
	most: number
): { bars: Bar[]; more: number; worked: number } {
	const span = to - from;
	const all = lanes
		.map((lane): Bar => {
			let worked = 0;
			const parts: Bar['parts'] = [];
			for (const [start, end, activity] of lane.segments) {
				const a = Math.max(start, from);
				const b = Math.min(end, to);
				if (b <= a || !SHOWN.includes(activity)) continue;
				if (activity === 'working') worked += b - a;
				parts.push({
					left: ((a - from) / span) * 100,
					width: ((b - a) / span) * 100,
					activity
				});
			}
			return { id: lane.id, label: lane.label, worked, parts };
		})
		.filter((b) => b.worked > 0)
		.sort((a, b) => b.worked - a.worked);
	return {
		bars: all.slice(0, most),
		more: Math.max(0, all.length - most),
		worked: all.reduce((sum, b) => sum + b.worked, 0)
	};
}

/**
 * The full hours to mark on a line of time.
 *
 * @param from - Its start, in milliseconds.
 * @param to - Its end.
 * @param every - Hours between two marks; they fall on multiples of it.
 * @returns Each mark's time and place, in percent of the span.
 */
export function hours(from: number, to: number, every: number): { at: number; left: number }[] {
	const out: { at: number; left: number }[] = [];
	const first = new Date(from);
	first.setMinutes(0, 0, 0);
	for (let at = first.getTime(); at <= to; at += HOUR)
		if (at >= from && new Date(at).getHours() % every === 0)
			out.push({ at, left: ((at - from) / (to - from)) * 100 });
	return out;
}

/** A disk this full, and a battery this low, want the owner. */
const DISK_PCT = 90;
const BATTERY_PCT = 15;

/**
 * What is wrong with a machine that is there, in a few words each.
 *
 * @param m - Its last report; none when it never sent one.
 */
export function troubles(
	m: Pick<MachineReport, 'disks' | 'battery' | 'reboot_pending'> | null
): string[] {
	if (!m) return [];
	return [
		...m.disks
			.map((d) => ({ path: d.path, pct: (100 * d.used) / (d.used + d.avail || 1) }))
			.filter((d) => d.pct >= DISK_PCT)
			.map((d) => `${d.path} is ${Math.floor(d.pct)}% full`),
		...(m.battery && m.battery.ac === false && m.battery.pct < BATTERY_PCT
			? [`battery at ${Math.round(m.battery.pct)}%`]
			: []),
		...(m.reboot_pending ? ['wants a reboot'] : [])
	];
}
