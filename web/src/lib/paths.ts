// A path as it is typed in a prompt: where it starts in the text, which
// directory it names so far, and the names of that directory put in order
// for what was typed of one. The plain half; asking the machine and the
// menu's state are in `paths.svelte.ts`.

import type { PathEntry } from './api/types';

/** A path that ends at the cursor. */
export type TypedPath = {
	/** Up to and with its last `/`, as a machine reads it. */
	dir: string;
	/** What follows: the start of a name, or nothing yet. */
	name: string;
	/** Where the name starts in the text. */
	from: number;
};

/** What may stand right after a path; anything else is the middle of a word. */
const ENDS = /[\s"'`)\]}>,;:|*]/;
/** The path at the end of a line: it starts with `/`, `./`, `../` or `~/`, at
 * a word's start or in a quote or a bracket, and holds a space only behind a
 * backslash. So no plain word is one (`src/`, `and/or`), nor is a web
 * address, a comment (`//`), a closing tag or a glob. */
const PATH = /(?:^|[\s"'`([{=])((?:~|\.{1,2})?\/(?!\/)(?:\\ |[^\s"'`])*)$/;

/**
 * The path that ends at the cursor, if there is one.
 *
 * @param text - The whole text.
 * @param caret - Where the cursor is in it.
 * @returns The path, or null where there is none.
 *
 * @example
 * pathAt('see ./src/ap', 12) // { dir: './src/', name: 'ap', from: 10 }
 */
export function pathAt(text: string, caret: number): TypedPath | null {
	if (caret < text.length && !ENDS.test(text[caret])) return null;
	const line = text.slice(text.lastIndexOf('\n', caret - 1) + 1, caret);
	const path = PATH.exec(line)?.[1];
	if (!path) return null;
	const slash = path.lastIndexOf('/');
	const typed = path.slice(slash + 1);
	return {
		dir: plain(path.slice(0, slash + 1)),
		name: plain(typed),
		from: caret - typed.length
	};
}

const plain = (typed: string) => typed.replaceAll('\\ ', ' ');

/**
 * The names that hold what was typed, in any case: those that start with it
 * first, hidden ones last, directories before files, then by name.
 *
 * @param entries - A directory's names, all of them.
 * @param typed - What was typed of one.
 * @returns The names to offer; none when the one left is a file typed whole.
 */
// NOTE: the machine cuts a long directory in the same order (`Pick` in `crates/core/src/completion.rs`)
export function rank(entries: readonly PathEntry[], typed: string): PathEntry[] {
	const wanted = typed.toLowerCase();
	const rows = entries
		.map((entry) => ({ entry, name: entry.name.toLowerCase() }))
		.filter(({ name }) => name.includes(wanted))
		.map((row) => ({
			...row,
			group:
				(row.name.startsWith(wanted) ? 0 : 4) +
				(row.name.startsWith('.') ? 2 : 0) +
				(row.entry.dir ? 0 : 1)
		}))
		.sort((a, b) => a.group - b.group || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
	if (rows.length === 1 && !rows[0].entry.dir && rows[0].entry.name === typed) return [];
	return rows.map(({ entry }) => entry);
}

/** What a taken name puts into the text: a space gets its backslash, a
 * directory its slash, so the next name can follow. */
export const written = (entry: PathEntry): string =>
	entry.name.replaceAll(' ', '\\ ') + (entry.dir ? '/' : '');
