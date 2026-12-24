// The web addresses of a text that is no markdown (a prompt, a message
// between sessions), so they can be shown as links. Claude's text comes
// from the hub as HTML with its links made, by the same rules
// (`address_start` and `address_end` in crates/core/src/markdown.rs).

export type Run = { text: string; href?: string };

// NOTE: only http(s) can match, so no text makes a link that runs a script
const ADDRESS = /(?<![\p{L}\p{N}])https?:\/\/(?=[\p{L}\p{N}])[^\s\p{Cc}<>"`|]+/giu;
const ENDS_SENTENCE = "?!.,:*_~'…”’»";

/** An address without what ends the sentence around it: punctuation, an
 * HTML entity, a bracket that was opened before the address. */
function trimmed(address: string): string {
	const count = (char: string) => address.split(char).length - 1;
	// NOTE: counted once, or a tail of brackets costs its square
	const spare: Record<string, number> = {
		')': count(')') - count('('),
		']': count(']') - count('[')
	};
	let end = address.length;
	while (end > 0) {
		const last = address[end - 1];
		if (spare[last] > 0) spare[last]--;
		else if (last === ';') {
			const entity = /&[a-z0-9#]{1,32};$/i.exec(address.slice(Math.max(0, end - 34), end));
			end -= entity ? entity[0].length - 1 : 0;
		} else if (!ENDS_SENTENCE.includes(last)) break;
		end--;
	}
	return address.slice(0, end);
}

/**
 * Cuts a text into plain runs and web addresses.
 *
 * @param text - The text as written.
 * @returns The runs in order; put together they are the text. One with a
 * `href` is an `http(s)://` address, without the punctuation after it.
 *
 * @example
 * linkRuns('see https://a.example.') // → [{ text: 'see ' }, { text: 'https://a.example', href: 'https://a.example' }, { text: '.' }]
 */
export function linkRuns(text: string): Run[] {
	const runs: Run[] = [];
	let done = 0;
	for (const match of text.matchAll(ADDRESS)) {
		const href = trimmed(match[0]);
		if (match.index > done) runs.push({ text: text.slice(done, match.index) });
		runs.push({ text: href, href });
		done = match.index + href.length;
	}
	if (done < text.length) runs.push({ text: text.slice(done) });
	return runs;
}
