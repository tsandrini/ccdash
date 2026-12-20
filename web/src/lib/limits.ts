// The long run of a usage limit, from the windows Analytics sends: how
// often it ran out, what a window usually leaves, how the spending spreads
// over the days, and where the open window stands against the ones before.
// Plain functions, no DOM.

import type { LimitHistory, LimitWindow } from './api/types';

/** A reading this high is the limit reached (the server rounds). */
export const FULL = 99.5;
/** A window past this much counts as near the limit. */
export const NEAR = 90;
/** A day with less than this many points spent is an idle one. */
const ACTIVE = 0.5;
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

/** The limit's name as the panel says it. */
export const limitName = (key: string) =>
	key === 'five_hour' ? '5-hour' : key === 'seven_day' ? '7-day' : key;

/** What one window of this limit is called. */
export const windowWord = (h: LimitHistory) => (h.window_ms >= 86_400_000 ? 'week' : 'window');

/** The middle of some values and how far they spread. */
export type Spread = {
	n: number;
	median: number;
	/** The middle half lies between `q1` and `q3`. */
	q1: number;
	q3: number;
	/** Nine in ten are at most this. */
	p90: number;
	mean: number;
	/** Sample standard deviation; 0 for one value. */
	sd: number;
	min: number;
	max: number;
};

/** The spread of `values`; null when there are none. */
export function spread(values: number[]): Spread | null {
	if (!values.length) return null;
	const v = [...values].sort((a, b) => a - b);
	const q = (p: number) => {
		const i = (v.length - 1) * p;
		const lo = Math.floor(i);
		return v[lo] + (v[Math.ceil(i)] - v[lo]) * (i - lo);
	};
	const mean = v.reduce((s, x) => s + x, 0) / v.length;
	const sd =
		v.length > 1 ? Math.sqrt(v.reduce((s, x) => s + (x - mean) ** 2, 0) / (v.length - 1)) : 0;
	return {
		n: v.length,
		median: q(0.5),
		q1: q(0.25),
		q3: q(0.75),
		p90: q(0.9),
		mean,
		sd,
		min: v[0],
		max: v.at(-1)!
	};
}

/**
 * Whether a window counts as one of its kind: it ran at least half its
 * length, or still runs. One cut short (a reset ahead of time, another
 * account) does not.
 */
export const counts = (w: LimitWindow, windowMs: number) =>
	w.open || w.end - w.start >= windowMs / 2;

/**
 * Whether a closed window's climb can be set beside another's: it ran
 * (nearly) its length and its readings start where it opened.
 */
export const compares = (w: LimitWindow, windowMs: number) =>
	w.from_start && w.end - w.start >= windowMs * 0.9;

export type Summary = {
	/** The windows that count, oldest first. */
	windows: LimitWindow[];
	/** The closed ones among them. */
	closed: LimitWindow[];
	/** Windows cut short. */
	short: number;
	/** Windows that reached 100 % (cut short or not). */
	full: LimitWindow[];
	/** Windows past `NEAR` that did not reach 100 %. */
	near: number;
	/** Time spent at 100 % before the resets, up to `now`. */
	lockedMs: number;
	/** Highest reading of each closed window. */
	peaks: Spread | null;
	/** What each closed window left at its reset. */
	left: Spread | null;
};

export function summary(h: LimitHistory, now: number): Summary {
	const windows = h.windows.filter((w) => counts(w, h.window_ms));
	const closed = windows.filter((w) => !w.open);
	const full = h.windows.filter((w) => w.full_at !== null);
	return {
		windows,
		closed,
		short: h.windows.length - windows.length,
		full,
		near: h.windows.filter((w) => w.full_at === null && w.peak >= NEAR).length,
		lockedMs: full.reduce((ms, w) => ms + Math.max(0, Math.min(w.end, now) - w.full_at!), 0),
		peaks: spread(closed.map((w) => w.peak)),
		left: spread(closed.map((w) => Math.max(0, 100 - w.peak)))
	};
}

export type Days = {
	/** `(local midnight, points)` from the first day with half a point or more spent. */
	days: [number, number][];
	/** Points of the whole days in the range with any spending. */
	active: Spread | null;
	/** The whole day that spent the most. */
	busiest: [number, number] | null;
	/** Whole days that spent nothing. */
	idle: number;
	/** Whole days from the first that spent anything. */
	whole: number;
	/** How much the active days differ: standard deviation over the mean. */
	variation: number | null;
};

/**
 * How a weekly limit's spending spread over the days. The figures count
 * only the days wholly inside `since..until`: the range's first and last
 * are partial (today too, while it runs).
 */
export function daily(h: LimitHistory, since: number, until: number): Days | null {
	const all = h.spent?.days ?? [];
	const first = all.findIndex(([, p]) => p >= ACTIVE);
	if (first < 0) return null;
	const days = all.slice(first);
	const whole = days.filter(([ts], i) => ts >= since && (days[i + 1]?.[0] ?? ts + DAY) <= until);
	const busy = whole.filter(([, p]) => p >= ACTIVE);
	const active = spread(busy.map(([, p]) => p));
	return {
		days,
		active,
		busiest: busy.reduce<[number, number] | null>((b, d) => (!b || d[1] > b[1] ? d : b), null),
		idle: whole.length - busy.length,
		whole: whole.length,
		variation: active && active.mean > 0 && active.n > 1 ? active.sd / active.mean : null
	};
}

/** A word for how much the active days differ. */
export const steadiness = (variation: number) =>
	variation < 0.4 ? 'Steady' : variation < 0.8 ? 'Uneven' : 'Spiky';

/** A window's highest reading `at` ms after it opened, from its curve. */
export function valueAt(w: LimitWindow, at: number): number {
	if (at >= w.last - w.start) return w.peak;
	let value = 0;
	for (const [t, v] of w.curve) {
		if (t > at) break;
		value = v;
	}
	return value;
}

export type Pace = {
	/** How long the open window has run. */
	elapsed: number;
	used: number;
	/** Where the closed windows were at the same point. */
	usual: Spread;
	/** Where the open one ends if the rest goes as each closed one went. */
	ends: Spread;
};

/**
 * The open window against the closed ones that ran their length, at the
 * same point of the window: null without an open window or two to
 * compare with. `used` is the live reading when there is one.
 */
export function pace(h: LimitHistory, now: number, used?: number): Pace | null {
	const open = h.windows.find((w) => w.open);
	const past = h.windows.filter((w) => !w.open && compares(w, h.window_ms));
	if (!open || past.length < 2) return null;
	const elapsed = Math.max(0, now - open.start);
	const at = (w: LimitWindow) => valueAt(w, elapsed);
	const current = used ?? open.peak;
	return {
		elapsed,
		used: current,
		usual: spread(past.map(at))!,
		ends: spread(past.map((w) => Math.min(100, current + w.peak - at(w))))!
	};
}

/** The median and middle half of `windows`' climbs, every `step` ms. */
export function band(
	windows: LimitWindow[],
	windowMs: number,
	step = 2 * HOUR
): { at: number; q1: number; median: number; q3: number }[] {
	if (windows.length < 2) return [];
	const out = [];
	for (let at = 0; at <= windowMs; at += step) {
		const s = spread(windows.map((w) => valueAt(w, at)))!;
		out.push({ at, q1: s.q1, median: s.median, q3: s.q3 });
	}
	return out;
}

/** The peak bins of the 5-hour windows: label and upper bound. */
export const PEAK_BINS: [string, number][] = [
	['<25%', 25],
	['25–50%', 50],
	['50–75%', 75],
	['75–90%', NEAR],
	['90–99%', FULL],
	['100%', Infinity]
];

/** How many windows peaked in each of `PEAK_BINS`. */
export function binPeaks(windows: LimitWindow[]): number[] {
	const counts = PEAK_BINS.map(() => 0);
	for (const w of windows) counts[PEAK_BINS.findIndex(([, below]) => w.peak < below)]++;
	return counts;
}

/** `days` summed into the buckets that start at `starts`, `bucketMs` long. */
export function perBucket(days: [number, number][], starts: number[], bucketMs: number): number[] {
	const sums = starts.map(() => 0);
	for (const [ts, points] of days) {
		const i = starts.findIndex((s) => ts >= s && ts < s + bucketMs);
		if (i >= 0) sums[i] += points;
	}
	return sums;
}
