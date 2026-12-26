// What the Projects page says of a project, or of the notes that belong to
// a whole workspace, in figures.

import type { Project } from './api/types';
import { plural } from './format.ts';

/** A project's notes in figures. */
export type CardFacts = {
	open: number;
	high: number;
	low: number;
	inProgress: number;
	/** The rest in words, nothing of what there is none of. */
	others: string[];
	/** Nothing was filed there yet. */
	empty: boolean;
};

/**
 * @param p - A project, or a workspace's own notes (`project` null).
 * @returns Its figures for a card.
 */
export function cardFacts(p: Project): CardFacts {
	const of = (priority: string) => p.issues.filter((i) => i.priority === priority).length;
	return {
		open: p.issues.length,
		high: of('high'),
		low: of('low'),
		inProgress: p.issues.filter((i) => i.in_progress).length,
		others: [
			p.closed.length ? `${p.closed.length} closed this week` : '',
			p.memories.length ? plural(p.memories.length, 'memory', 'memories') : '',
			p.docs.length ? plural(p.docs.length, 'doc') : '',
			p.reports.length ? plural(p.reports.length, 'report') : ''
		].filter(Boolean),
		empty:
			!p.issues.length &&
			!p.closed.length &&
			!p.memories.length &&
			!p.docs.length &&
			!p.reports.length &&
			!p.latest
	};
}
