// Ported from the author's own ACL module.
//
// The marks beside a permission that grants more than its line says: the
// word each is shown as and what it means. Which permission carries which
// mark is the hub's to say (`hint` in the catalogue,
// `crates/data/src/permissions.rs`); the words are the documentation's
// (`docs/security.md`, "What a token may do"). Nothing here imports
// anything, so the tests read it too.

import type { Hint } from '../api/types';

/** A mark as the picker shows it. */
export type HintWords = {
	/** The word on the badge. */
	label: string;
	/** What the mark means, as a sentence: the badge's tooltip and the legend. */
	meaning: string;
};

/** The words of each mark the catalogue knows. */
export const HINTS: Record<Hint, HintWords> = {
	escalation: {
		label: 'more',
		meaning:
			'Reaches further than its line says: it comes to running code on a machine, or to widening what there is to hold.'
	},
	sensitive: {
		label: 'care',
		meaning:
			'Reads or changes what not every holder should: what is put into every session, the settings, the private projects.'
	}
};

/**
 * The words of a permission's mark.
 *
 * @param hint - The catalogue's hint; null for a permission without one.
 * @returns Nothing for a permission without a mark, and for a mark this
 *   panel does not know (a newer hub's).
 *
 * @example
 * hintWords('escalation')?.label // 'more'
 */
export function hintWords(hint: Hint | null): HintWords | null {
	return (hint && HINTS[hint]) || null;
}

/**
 * A permission as it is said to someone who does not see it: its code,
 * its mark and what it allows.
 *
 * @param permission - The catalogue's entry.
 * @returns One line, the mark's word between the code and the description.
 *
 * @example
 * spoken({ code: 'shells:use', hint: 'escalation', description: 'Open shells' }) // 'shells:use (more): Open shells'
 */
export function spoken(permission: {
	code: string;
	description: string;
	hint: Hint | null;
}): string {
	const mark = hintWords(permission.hint);
	return `${permission.code}${mark ? ` (${mark.label})` : ''}: ${permission.description}`;
}
