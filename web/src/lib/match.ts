// Search as a person types it: words in any order, in any case, with or
// without the accents; and a text cut into the runs that matched, so a
// table can mark them.

export type Part = { text: string; hit: boolean };

/** A text without case and accents, with where each of its characters came from. */
function fold(text: string): { folded: string; from: number[] } {
	let folded = '';
	const from: number[] = [];
	for (let index = 0; index < text.length; index++) {
		const plain = text[index].normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
		for (const char of plain) {
			folded += char;
			from.push(index);
		}
	}
	return { folded, from };
}

/** A text as search sees it: lowercased, accents dropped. */
export const folded = (text: string): string => fold(text).folded;

/**
 * The words of a search.
 *
 * @param query - What was typed.
 * @returns The words folded, each once, the longest first.
 *
 * @example
 * searchWords('Fix  LOGIN fix') // ['login', 'fix']
 */
export function searchWords(query: string): string[] {
	const words = folded(query).split(/\s+/).filter(Boolean);
	return [...new Set(words)].sort((a, b) => b.length - a.length);
}

/** Whether a folded text has every word of a search. */
export const hasWords = (text: string, words: readonly string[]): boolean =>
	words.every((word) => text.includes(word));

/**
 * A text as runs that match one of the words and runs that do not.
 *
 * @param text - The text as it is shown.
 * @param words - The search's words ({@link searchWords}).
 * @returns The runs in order; touching matches are one run. Empty for an
 *   empty text.
 *
 * @example
 * highlightParts('fix-login', ['log'])
 * // [{ text: 'fix-', hit: false }, { text: 'log', hit: true }, { text: 'in', hit: false }]
 */
export function highlightParts(text: string, words: readonly string[]): Part[] {
	if (!text || !words.length) return text ? [{ text, hit: false }] : [];
	const { folded: plain, from } = fold(text);
	const hit = new Array<boolean>(text.length).fill(false);
	for (const word of words) {
		if (!word) continue;
		for (let at = plain.indexOf(word); at !== -1; at = plain.indexOf(word, at + 1))
			for (let index = at; index < at + word.length; index++) hit[from[index]] = true;
	}
	const parts: Part[] = [];
	for (let index = 0; index < text.length; index++) {
		const last = parts[parts.length - 1];
		if (last && last.hit === hit[index]) last.text += text[index];
		else parts.push({ text: text[index], hit: hit[index] });
	}
	return parts;
}

/**
 * The stretch of a text around the first place one of the words is in it.
 *
 * @param text - The text as it is shown.
 * @param words - The search's words ({@link searchWords}).
 * @param width - About how many characters to keep.
 * @returns The stretch, cut at spaces, with `…` where it was cut; null when
 *   no word is in the text.
 *
 * @example
 * passage('one two three four five', ['four'], 10) // '…three four five'
 */
export function passage(text: string, words: readonly string[], width = 160): string | null {
	const { folded: plain, from } = fold(text);
	let first = -1;
	for (const word of words) {
		const at = word ? plain.indexOf(word) : -1;
		if (at !== -1 && (first === -1 || at < first)) first = at;
	}
	if (first === -1) return null;
	const center = from[first];
	let start = Math.max(0, center - Math.floor(width / 3));
	let end = Math.min(text.length, start + width);
	start = Math.max(0, end - width);
	if (start > 0) {
		const space = text.indexOf(' ', start);
		if (space !== -1 && space < center) start = space + 1;
	}
	if (end < text.length) {
		const space = text.lastIndexOf(' ', end);
		if (space > center) end = space;
	}
	return `${start > 0 ? '…' : ''}${text.slice(start, end).trim()}${end < text.length ? '…' : ''}`;
}
