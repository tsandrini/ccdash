// Reports: what the Reports table shows of the hub's list and how its rows
// say where a report belongs and what of its abstract a search found.
// Nothing here holds state or imports anything, so the tests read it too.

import type { Hit, ReportCard } from './api/types';

/** What the Reports table shows, as a page keeps it (its address, or while a tab is open). */
export type ReportsView = {
	q: string;
	/** As `encodeSort` writes it, by the names the hub sorts by. */
	sort: string;
	page: number;
	size: number;
	/** The workspaces and projects (`workspace/project`) picked; none is all. */
	ws: string[];
	project: string[];
	/** When they were made (`rangeText`); two empty texts are any time. */
	from: string;
	to: string;
	/** The archived reports are listed too. */
	archived: boolean;
	/** The columns not shown. */
	cols: string[];
};

/** The table on a first visit: the newest first. */
export const reportsView = (): ReportsView => ({
	q: '',
	sort: '-made',
	page: 1,
	size: 25,
	ws: [],
	project: [],
	from: '',
	to: '',
	archived: false,
	cols: ['bytes', 'host', 'version']
});

/** When a report's file was last published: what the hub kept, else when its note changed. */
export const publishedAt = (r: Pick<ReportCard, 'published_at' | 'updated_at'>): number =>
	r.published_at ?? r.updated_at;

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
 * A stretch of a report's abstract as text to read in a line.
 *
 * @param markdown - The stretch (`ReportCard.passage`).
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
