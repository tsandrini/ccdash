// A span of time as a list is asked for it: the last N minutes (it moves
// with the clock), a calendar span the hub resolves (`now/d` to `now`:
// today so far), or two moments. Resolving, moving, doubling and saying it,
// its form in the address and in a request; the pickers are in
// `components/time-range/`. The clock on the wall is the device's. Nothing
// here holds state, so the tests read it too.

/** The last `minutes`, two bounds in the hub's grammar
 * (`crates/data/src/time_range.rs`), or two moments (ms). */
export type TimeRange =
	| { kind: 'relative'; minutes: number }
	| { kind: 'expression'; from: string; to: string }
	| { kind: 'absolute'; from: number; to: number };

/** Two moments (ms). */
export type Span = { from: number; to: number };

/** Why two inputs are not a range. */
export type RangeProblem = 'incomplete' | 'backwards' | 'future';

const MINUTE = 60_000;
const EXPRESSION = /^now(?:-(\d+)([smhdwMy]))?(?:\/([smhdwMy]))?$/;
const EXACT: Record<string, number> = { s: 1000, m: MINUTE, h: 60 * MINUTE };

/** `n` units before `time`: days and longer keep the time on the clock. */
function before(time: number, n: number, unit: string): number {
	if (unit in EXACT) return time - n * EXACT[unit];
	const at = new Date(time);
	if (unit === 'd' || unit === 'w') {
		at.setDate(at.getDate() - n * (unit === 'w' ? 7 : 1));
		return at.getTime();
	}
	const day = at.getDate();
	at.setDate(1);
	at.setMonth(at.getMonth() - n * (unit === 'y' ? 12 : 1));
	// a month back from the 31st is the last day of a shorter month
	const days = new Date(at.getFullYear(), at.getMonth() + 1, 0).getDate();
	at.setDate(Math.min(day, days));
	return at.getTime();
}

/** The start of the unit `time` lies in (weeks start on Monday). */
function startOf(time: number, unit: string): number {
	const at = new Date(time);
	if (unit === 's' || unit === 'm') return Math.floor(time / EXACT[unit]) * EXACT[unit];
	if (unit === 'h') return startOf(time, 'm') - at.getMinutes() * MINUTE;
	const [year, month, day] = [at.getFullYear(), at.getMonth(), at.getDate()];
	if (unit === 'd') return new Date(year, month, day).getTime();
	if (unit === 'w') return new Date(year, month, day - ((at.getDay() + 6) % 7)).getTime();
	return new Date(year, unit === 'M' ? month : 0, 1).getTime();
}

/**
 * Resolves a bound of the hub's grammar as the hub does: `now`,
 * `now-<n><unit>`, `now/<unit>`, `now-<n><unit>/<unit>`; units `s`, `m`
 * minutes, `h`, `d`, `w`, `M` months, `y`.
 *
 * @param expression - The bound.
 * @param now - The moment `now` stands for.
 * @returns The moment, or null for a text that is no such bound.
 *
 * @example
 * resolveExpression('now-1d/d', Date.now()) // yesterday's midnight
 */
export function resolveExpression(expression: string, now: number): number | null {
	const match = EXPRESSION.exec(expression.trim());
	if (!match) return null;
	const [, count, unit, floor] = match;
	const time = unit ? before(now, Number(count), unit) : now;
	return floor ? startOf(time, floor) : time;
}

/** The moments a range covers now. */
export function resolveRange(range: TimeRange, now: number): Span {
	if (range.kind === 'relative') return { from: now - range.minutes * MINUTE, to: now };
	if (range.kind === 'absolute') return { from: range.from, to: range.to };
	return {
		from: resolveExpression(range.from, now) ?? now,
		to: resolveExpression(range.to, now) ?? now
	};
}

/**
 * A span moved by its own length (a picker's arrows).
 *
 * @param direction - -1 is back in time, 1 forward, which never passes `now`.
 * @returns The span; null when it reaches `now` already.
 */
export function shiftSpan({ from, to }: Span, direction: 1 | -1, now: number): Span | null {
	const length = to - from;
	if (direction === -1) return { from: from - length, to: from };
	// NOTE: a minute's slack: an end typed to the minute is now
	if (to >= now - MINUTE) return null;
	const end = Math.min(now, to + length);
	return { from: end - length, to: end };
}

/** Twice a span around the same middle, never past `now` nor longer than `most` (ms). */
export function doubleSpan({ from, to }: Span, now: number, most = Infinity): Span {
	const length = Math.min((to - from) * 2, most);
	const end = Math.min(now, (from + to) / 2 + length / 2);
	return { from: end - length, to: end };
}

/** A range moved by its own length; null when there is nowhere to go that way. */
export function shiftRange(range: TimeRange, direction: 1 | -1, now: number): TimeRange | null {
	const span = shiftSpan(resolveRange(range, now), direction, now);
	return span && { kind: 'absolute', ...span };
}

/** Twice a range around the same middle, never past `now`. */
export const zoomOut = (range: TimeRange, now: number): TimeRange => ({
	kind: 'absolute',
	...doubleSpan(resolveRange(range, now), now)
});

const pad = (value: number) => String(value).padStart(2, '0');

/** A moment as the value of an `<input type="datetime-local">`. */
export function toInputValue(time: number): string {
	const at = new Date(time);
	const day = [at.getFullYear(), pad(at.getMonth() + 1), pad(at.getDate())].join('-');
	return `${day}T${pad(at.getHours())}:${pad(at.getMinutes())}`;
}

/** The moment such a value (or `YYYY-MM-DD HH:MM[:SS]`) names; null when it names none. */
export function fromInputValue(text: string): number | null {
	const match = /^(\d{4})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2})(?::(\d{2}))?$/.exec(text.trim());
	if (!match) return null;
	const [year, month, day, hour, minute, second] = match.slice(1).map((part) => Number(part ?? 0));
	const time = new Date(year, month - 1, day, hour, minute, second).getTime();
	// NOTE: `new Date` rolls 31 February over instead of refusing it
	return toInputValue(time).startsWith(`${match[1]}-${match[2]}-${match[3]}`) ? time : null;
}

/** What is wrong with two inputs as a range, or null. */
export function rangeProblem(
	from: number | null,
	to: number | null,
	now: number
): RangeProblem | null {
	if (from === null || to === null) return 'incomplete';
	if (from >= to) return 'backwards';
	return from > now ? 'future' : null;
}

/** Why Apply refuses, in words. */
export const PROBLEM: Record<RangeProblem, string> = {
	incomplete: 'Fill in both From and To',
	backwards: 'From must be before To',
	future: 'The range starts in the future'
};

/** A quick range: its name and what it applies. */
export type Preset = { id: string; label: string; range: TimeRange };

const last = (id: string, label: string, minutes: number): Preset => ({
	id: `last_${id}`,
	label: `Last ${label}`,
	range: { kind: 'relative', minutes }
});
const span = (id: string, label: string, from: string, to = 'now'): Preset => ({
	id,
	label,
	range: { kind: 'expression', from, to }
});

/** The quick ranges in the order the picker lists them: the last so long,
 * the current day, week, month and year so far, and whole ones before. */
export const PRESETS: readonly Preset[] = [
	last('5m', '5 minutes', 5),
	last('15m', '15 minutes', 15),
	last('30m', '30 minutes', 30),
	last('1h', '1 hour', 60),
	last('3h', '3 hours', 180),
	last('6h', '6 hours', 360),
	last('12h', '12 hours', 720),
	last('24h', '24 hours', 1440),
	last('2d', '2 days', 2 * 1440),
	last('7d', '7 days', 7 * 1440),
	last('30d', '30 days', 30 * 1440),
	last('90d', '90 days', 90 * 1440),
	span('last_6M', 'Last 6 months', 'now-6M'),
	span('last_1y', 'Last 1 year', 'now-1y'),
	span('last_2y', 'Last 2 years', 'now-2y'),
	span('last_5y', 'Last 5 years', 'now-5y'),
	span('today_so_far', 'Today so far', 'now/d'),
	span('this_week_so_far', 'This week so far', 'now/w'),
	span('this_month_so_far', 'This month so far', 'now/M'),
	span('this_year_so_far', 'This year so far', 'now/y'),
	span('yesterday', 'Yesterday', 'now-1d/d', 'now/d'),
	span('day_before_yesterday', 'Day before yesterday', 'now-2d/d', 'now-1d/d'),
	span('this_day_last_week', 'This day last week', 'now-7d/d', 'now-6d/d'),
	span('previous_week', 'Previous week', 'now-1w/w', 'now/w'),
	span('previous_month', 'Previous month', 'now-1M/M', 'now/M'),
	span('previous_year', 'Previous year', 'now-1y/y', 'now/y')
];

/** Whether two ranges are the same choice. */
export function sameRange(a: TimeRange | null, b: TimeRange | null): boolean {
	if (a === null || b === null) return a === b;
	const [x, y] = [rangeText(a), rangeText(b)];
	return x.from === y.from && x.to === y.to;
}

/** Two moments in words, the day once when they share it: `2026-10-21 12:00 – 13:00`. */
export function spanText({ from, to }: Span): string {
	const [start, end] = [from, to].map((time) => toInputValue(time).replace('T', ' '));
	return `${start} – ${start.slice(0, 10) === end.slice(0, 10) ? end.slice(11) : end}`;
}

/** What the picker's button says: the quick range's name, or the two moments. */
export const rangeLabel = (range: TimeRange, now: number): string =>
	PRESETS.find((p) => sameRange(p.range, range))?.label ?? spanText(resolveRange(range, now));

/** What a page's view keeps of a range, in its address too; two empty texts are no range. */
export type RangeText = { from: string; to: string };

/**
 * A range as text: in the hub's grammar, or ISO 8601 for two moments.
 *
 * @example
 * rangeText({ kind: 'relative', minutes: 60 }) // { from: 'now-60m', to: '' }
 */
export function rangeText(range: TimeRange | null): RangeText {
	if (!range) return { from: '', to: '' };
	if (range.kind === 'relative') return { from: `now-${range.minutes}m`, to: '' };
	if (range.kind === 'absolute')
		return { from: new Date(range.from).toISOString(), to: new Date(range.to).toISOString() };
	return { from: range.from, to: range.to.trim() === 'now' ? '' : range.to };
}

/** The range two texts say; null when they say none (a link written badly). */
export function rangeOf({ from, to }: RangeText): TimeRange | null {
	[from, to] = [from.trim(), to.trim()];
	if (!from) return null;
	const minutes = Number(/^now-(\d+)m$/.exec(from)?.[1] ?? 0);
	if (minutes > 0 && !to) return { kind: 'relative', minutes };
	// NOTE: any moment inside every unit tells whether the bounds run forward
	const some = new Date(2026, 7, 19, 12, 34, 56).getTime();
	const [first, last] = [from, to || 'now'].map((bound) => resolveExpression(bound, some));
	if (first !== null && last !== null)
		return first < last ? { kind: 'expression', from, to: to || 'now' } : null;
	const [start, end] = [Date.parse(from), Date.parse(to)];
	return start < end ? { kind: 'absolute', from: start, to: end } : null;
}

/** The device's time zone, by whose days the hub goes; undefined where the browser does not know. */
export function deviceZone(): string | undefined {
	const { timeZone } = Intl.DateTimeFormat().resolvedOptions();
	return timeZone && timeZone !== 'Etc/Unknown' ? timeZone : undefined;
}

/** A range in a request (`docs/development.md`, "Lists"). */
export type RangeQuery = { datetime_from?: string; datetime_to?: string; tz?: string };

/**
 * A range as a list of the API takes it. An expression goes as it is: the
 * hub's clock says when now is, and midnight is the device's.
 *
 * @example
 * rangeQuery({ kind: 'relative', minutes: 15 }) // { datetime_from: 'now-15m' }
 */
export function rangeQuery(range: TimeRange | null): RangeQuery {
	const { from, to } = rangeText(range);
	return {
		datetime_from: from || undefined,
		datetime_to: to || undefined,
		tz: range?.kind === 'expression' ? deviceZone() : undefined
	};
}
