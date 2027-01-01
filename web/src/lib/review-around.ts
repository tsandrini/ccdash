// The lines around a file's changes: which of the whole file show, and
// which are left out between them. Plain functions, no DOM.

import { rowKey, type Hunk, type Row } from './review.ts';

/** Lines by their numbers in the file as it was, which stay while it is
 * worked on: the first and the last. */
export type Range = [number, number];
/** All of a file. */
export const ALL: Range = [1, Infinity];
/** So many lines come with each ask. */
export const STEP = 20;
/** Git's own: so many lines stand around a change without asking. */
const AROUND = 3;

/**
 * The hunks of a file with more lines around them than git gave.
 *
 * @param rows - Every line of the file's diff with the whole file in it.
 * @param shown - What was asked for.
 * @param git - The hunks as git made them: one that still begins where it
 *   did keeps what it says it is in.
 * @returns The hunks, and how many lines are left out after the last one.
 */
export function around(
	rows: Row[],
	shown: Range[],
	git: Hunk[] = []
): { hunks: Hunk[]; rest: number } {
	const about = new Map(git.filter((h) => h.rows.length).map((h) => [rowKey(h.rows[0]), h.about]));
	const keep = new Uint8Array(rows.length);
	rows.forEach((r, i) => {
		if (r.kind !== 'same') keep.fill(1, Math.max(0, i - AROUND), i + AROUND + 1);
		else if (shown.some(([from, to]) => r.old! >= from && r.old! <= to)) keep[i] = 1;
	});
	const hunks: Hunk[] = [];
	let hunk: Hunk | null = null;
	let skipped = 0;
	rows.forEach((r, i) => {
		if (!keep[i]) {
			hunk = null;
			skipped++;
			return;
		}
		if (!hunk) {
			hunk = { skipped, about: about.get(rowKey(r)) ?? '', rows: [] };
			hunks.push(hunk);
			skipped = 0;
		}
		hunk.rows.push(r);
	});
	return { hunks, rest: skipped };
}

const lastOld = (h: Hunk | undefined) => h?.rows.findLast((r) => r.old !== null)?.old ?? 0;

/** What is left out before each hunk; null where nothing is. */
export const gapsOf = (hunks: Hunk[]): (Range | null)[] =>
	hunks.map((h, i) => {
		const from = lastOld(hunks[i - 1]) + 1;
		const to = (h.rows.find((r) => r.old !== null)?.old ?? 0) - 1;
		return to >= from ? [from, to] : null;
	});

/** What comes after the last hunk, as far as it goes. */
export const restOf = (hunks: Hunk[]): Range => [lastOld(hunks.at(-1)) + 1, Infinity];

/** Whether lines may come after the last hunk: git stops early only at the end of a file. */
export const mayGoOn = (hunks: Hunk[]): boolean => {
	const rows = hunks.at(-1)?.rows ?? [];
	return rows.length > AROUND && rows.slice(-AROUND).every((r) => r.kind === 'same');
};

/**
 * Where a line that nothing changed is now.
 *
 * @param old - Its number in the file as it was.
 * @param rows - The file's diff, as git gave it.
 */
export function nowOf(old: number, rows: Row[]): number {
	const near = rows.findLast((r) => r.kind === 'same' && r.old! <= old);
	return near ? old + near.now! - near.old! : old;
}
