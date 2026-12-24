// The lists the hub pages: what the panel asks them and what it makes of
// their filters' choices. `paged.svelte.ts` reads them. Nothing here holds
// state, so the tests read it too.

import type { FilterChoice } from './api/types';

/** The longest search the hub takes, in characters (`list::MAX_Q`). */
export const MAX_Q = 200;

/** What every list of the API takes (`docs/development.md`, "Lists"). */
export type ListQuery = {
	/** Rows of a page, 1 to 1000. */
	limit?: number;
	offset?: number;
	/** Every word must match. */
	q?: string;
	order_by?: string;
	order_dir?: 'asc' | 'desc';
};

/** The page `page`, from one, of `size` rows. */
export const pageQuery = (page: number, size: number) => ({
	limit: size,
	offset: (Math.max(1, page) - 1) * size
});

/**
 * A table's sorting (`encodeSort`) as the API takes it.
 *
 * @param sort - `-made`, `title`; the first key alone counts.
 * @param known - What the list sorts by.
 * @returns The order; nothing, so the list's own, for a sorting it does
 *   not have (an old link).
 *
 * @example
 * orderQuery('-made', ['made']) // { order_by: 'made', order_dir: 'desc' }
 */
export function orderQuery(
	sort: string,
	known: readonly string[]
): Pick<ListQuery, 'order_by' | 'order_dir'> {
	const [first = ''] = sort.split(',');
	const desc = first.startsWith('-');
	const name = desc ? first.slice(1) : first;
	return known.includes(name) ? { order_by: name, order_dir: desc ? 'desc' : 'asc' } : {};
}

/**
 * The choices of a filter as its button lists them, by name; one picked
 * earlier that no row has now stays with 0, so it can be unpicked.
 *
 * @param choices - What the hub counted.
 * @param picked - What is picked now.
 * @param labelOf - A value's name.
 */
export function facetOptions(
	choices: readonly FilterChoice[],
	picked: readonly string[],
	labelOf: (value: string) => string = String
): { value: string; label: string; count: number }[] {
	const gone = picked.filter((value) => !choices.some((c) => c.value === value));
	return [...choices, ...gone.map((value) => ({ value, count: 0 }))]
		.map(({ value, count }) => ({ value, label: labelOf(value), count }))
		.sort((a, b) => a.label.localeCompare(b.label));
}

/** Rows with more after them; a row that moved down between two reads is there once. */
export function joined<T>(rows: readonly T[], more: readonly T[], key: (row: T) => string): T[] {
	const have = new Set(rows.map(key));
	return [...rows, ...more.filter((row) => !have.has(key(row)))];
}
