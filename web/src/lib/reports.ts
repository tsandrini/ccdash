// Reports: what the Reports table makes of the hub's reports — a row per
// report with where it belongs, when it was made and its abstract as text
// to search. Nothing here holds state or imports anything, so the tests
// read it too.

import type { Hit, ReportCard } from './api/types';

/** How long ago a report was made, in steps that do not overlap. */
export type Period = 'today' | 'week' | 'month' | 'earlier';

/** The periods in order, with their names in the filter. */
export const PERIODS: readonly (readonly [Period, string])[] = [
	['today', 'Today'],
	['week', 'This week'],
	['month', 'This month'],
	['earlier', 'Earlier']
];

const DAY_MS = 86_400_000;

/** Local midnight before `ts`: a day that stays the same while the clock ticks. */
export const midnight = (ts: number): number => {
	const day = new Date(ts);
	day.setHours(0, 0, 0, 0);
	return day.getTime();
};

/** The local day of `ts` as `YYYY-MM-DD`. */
export function localDay(ts: number): string {
	const d = new Date(ts);
	const pad = (n: number) => String(n).padStart(2, '0');
	return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** When a report's file was last published: what the hub kept, else when its note changed. */
export const publishedAt = (r: Pick<ReportCard, 'published_at' | 'updated_at'>): number =>
	r.published_at ?? r.updated_at;

/**
 * When a report was made.
 *
 * @param r - The report.
 * @returns The local midnight of the day its publisher named (an import of
 *   an older file), never later than it was published; the moment it was
 *   published when it named none, named that same day (here or in UTC, as
 *   the hub writes a file's day), or named a day no calendar has.
 *
 * @example
 * madeAt({ date: '2026-06-23', published_at: Date.parse('2026-11-05T15:01'), updated_at: 0 })
 * // local midnight of 23 June 2026
 */
export function madeAt(r: Pick<ReportCard, 'date' | 'published_at' | 'updated_at'>): number {
	const published = publishedAt(r);
	const day = r.date?.match(/^(\d{4})-(\d{2})-(\d{2})$/);
	if (
		!day ||
		r.date === localDay(published) ||
		r.date === new Date(published).toISOString().slice(0, 10)
	)
		return published;
	const [y, m, d] = [Number(day[1]), Number(day[2]) - 1, Number(day[3])];
	const made = new Date(y, m, d);
	// NOTE: `new Date` rolls an impossible day over (2026-13-45) instead of refusing it
	if (made.getFullYear() !== y || made.getMonth() !== m || made.getDate() !== d) return published;
	return Math.min(made.getTime(), published);
}

/**
 * The period a moment falls in, seen from `now`, by local calendar days.
 *
 * @param ts - When it was published (ms).
 * @param now - The present (ms).
 * @returns `today` for this calendar day, `week` for the six before it,
 *   `month` for the 23 before those (30 days in all), `earlier` past that.
 *
 * @example
 * periodOf(now - 2 * 86_400_000, now) // 'week'
 */
export function periodOf(ts: number, now: number): Period {
	const days = Math.round((midnight(now) - midnight(ts)) / DAY_MS);
	if (days <= 0) return 'today';
	if (days < 7) return 'week';
	if (days < 30) return 'month';
	return 'earlier';
}

/** What the project filter goes by: the workspace and the project, '' for
 * a report of the whole workspace. */
export const projectKey = (card: Pick<Hit, 'workspace' | 'project'>): string =>
	`${card.workspace}/${card.project ?? ''}`;

/**
 * Where a report belongs, as the table says it.
 *
 * @param card - The report.
 * @param withWorkspace - Name the workspace too (several are in view).
 * @returns `ws / project`, the project alone, or the workspace or '' for a
 *   report of the whole workspace.
 */
export function whereOf(card: Pick<Hit, 'workspace' | 'project'>, withWorkspace: boolean): string {
	if (!card.project) return withWorkspace ? card.workspace : '';
	return withWorkspace ? `${card.workspace} / ${card.project}` : card.project;
}

/**
 * A report's abstract as text to search and read in a line.
 *
 * @param markdown - The abstract (the note's body).
 * @returns It without the brackets of `[[links]]`, markdown's emphasis and
 *   code ticks, and a heading's or a list item's mark, its spaces
 *   collapsed.
 *
 * @example
 * readable('- the **antenna** of [[phaadr1v6]]') // 'the antenna of phaadr1v6'
 */
export function readable(markdown: string): string {
	return markdown
		.replace(/^\s*(?:#+|[-*+]|\d+\.)\s+/gm, '')
		.replace(/\[\[|\]\]|\*\*|__|`/g, '')
		.replace(/\s+/g, ' ')
		.trim();
}

/** A filter's choice with how many of the rows have it. */
export type Choice = { value: string; label: string; count: number };

/**
 * The choices of a filter: each value the rows have, counted, in the order
 * given; a value picked earlier stays listed with 0 so it can be unpicked.
 *
 * @param rows - Every row (the other filters not applied).
 * @param valueOf - A row's value.
 * @param labelOf - A value's name.
 * @param picked - What is picked now.
 * @param order - The values in the order to list them; by name without it.
 */
export function choices<R>(
	rows: readonly R[],
	valueOf: (row: R) => string,
	labelOf: (value: string) => string,
	picked: readonly string[],
	order?: readonly string[]
): Choice[] {
	const counts: Record<string, number> = {};
	for (const row of rows) {
		const value = valueOf(row);
		counts[value] = (counts[value] ?? 0) + 1;
	}
	for (const value of picked) counts[value] ??= 0;
	const values = order
		? order.filter((value) => value in counts)
		: Object.keys(counts).sort((a, b) => labelOf(a).localeCompare(labelOf(b)));
	return values.map((value) => ({ value, label: labelOf(value), count: counts[value] }));
}
