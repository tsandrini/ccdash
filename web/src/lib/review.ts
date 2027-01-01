// A worktree's changes as something to review: a file's diff as rows with
// their line numbers, what differs inside a changed line, what is new in a
// file since you last looked at it, and where a remark on a line stands after
// the file changed. Plain functions, no DOM. The message the remarks become
// is `review-message.ts`.

import { diffOf } from './linediff.ts';

/** A line of a file's diff: on both sides, only before, only now. */
export type Row = {
	kind: 'same' | 'del' | 'add';
	/** Its number before; null for a line that is new. */
	old: number | null;
	/** Its number now; null for a line that is gone. */
	now: number | null;
	text: string;
};

/** Changed lines that stand together, with some around them. */
export type Hunk = {
	/** Lines that did not change between the hunk before and this one. */
	skipped: number;
	/** What git says it is in: a function, a heading. */
	about: string;
	rows: Row[];
};

/** The hunks of one file's unified diff. */
export function hunksOf(diff: string): Hunk[] {
	const out: Hunk[] = [];
	let old = 0;
	let now = 0;
	let hunk: Hunk | null = null;
	for (const line of diff.split('\n')) {
		const head = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/.exec(line);
		if (head) {
			const from = Number(head[2]);
			hunk = { skipped: Math.max(0, from - Math.max(now, 1)), about: head[3], rows: [] };
			old = Number(head[1]);
			now = from;
			out.push(hunk);
		} else if (!hunk) continue;
		else if (line.startsWith('+')) hunk.rows.push(row('add', null, now++, line));
		else if (line.startsWith('-')) hunk.rows.push(row('del', old++, null, line));
		else if (line.startsWith(' ')) hunk.rows.push(row('same', old++, now++, line));
	}
	return out;
}
const row = (kind: Row['kind'], old: number | null, now: number | null, line: string): Row => ({
	kind,
	old,
	now,
	text: line.slice(1)
});

const solid = (text: string) => text.replace(/\s+/g, '');

/**
 * The hunks as they are when spaces do not count: a line that only moved in
 * or out is one that stayed, and a hunk of nothing else is gone.
 */
export function withoutBlanks(hunks: Hunk[]): Hunk[] {
	const out: Hunk[] = [];
	let left = 0;
	for (const h of hunks) {
		const rows: Row[] = [];
		for (let i = 0; i < h.rows.length;) {
			if (h.rows[i].kind === 'same') {
				rows.push(h.rows[i++]);
				continue;
			}
			const [gone, came, next] = run(h.rows, i);
			const lines = diffOf(
				gone.map((r) => solid(r.text)),
				came.map((r) => solid(r.text))
			).lines;
			let [a, b] = [0, 0];
			for (const { kind } of lines) {
				if (kind === 'del') rows.push(gone[a++]);
				else if (kind === 'add') rows.push(came[b++]);
				else rows.push({ ...came[b++], kind: 'same', old: gone[a++].old });
			}
			i = next;
		}
		if (rows.some((r) => r.kind !== 'same')) {
			out.push({ ...h, skipped: h.skipped + left, rows });
			left = 0;
		} else left += h.skipped + rows.length;
	}
	return out;
}

/** A place a word is in: the line, and which of the times it is there. */
export type Found = { path: string; key: string; nth: number };

/** Every place `word` (lower case) is in the lines of a file's change. */
export function foundIn(path: string, hunks: Hunk[], word: string): Found[] {
	const out: Found[] = [];
	for (const h of hunks)
		for (const r of h.rows) {
			const times = r.text.toLowerCase().split(word).length - 1;
			for (let nth = 0; nth < times; nth++) out.push({ path, key: rowKey(r), nth });
		}
	return out;
}

/** Names a row within its file: `n12` for a line that is there now, `o12`
 * for one that is gone. */
export const rowKey = (r: Row) => (r.now === null ? `o${r.old}` : `n${r.now}`);

/** Two halves of a row where the sides stand beside each other. */
export type Pair = { left: Row | null; right: Row | null };

/** The rows as two columns: what went away beside what came for it. */
export function sideBySide(rows: Row[]): Pair[] {
	const out: Pair[] = [];
	for (let i = 0; i < rows.length;) {
		if (rows[i].kind === 'same') {
			out.push({ left: rows[i], right: rows[i] });
			i++;
			continue;
		}
		const [gone, came, next] = run(rows, i);
		for (let n = 0; n < Math.max(gone.length, came.length); n++)
			out.push({ left: gone[n] ?? null, right: came[n] ?? null });
		i = next;
	}
	return out;
}

/** The lines that went and came at `from`, and where they end. */
function run(rows: Row[], from: number): [Row[], Row[], number] {
	let i = from;
	while (i < rows.length && rows[i].kind === 'del') i++;
	const gone = rows.slice(from, i);
	const mid = i;
	while (i < rows.length && rows[i].kind === 'add') i++;
	return [gone, rows.slice(mid, i), i];
}

/** A part of a line, by its characters: from, up to. */
export type Span = [number, number];
/** Above this many words a line is not compared word by word. */
const WORDS_MAX = 400;
/** Below this share of common text two lines are different lines. */
const ALIKE = 0.45;

const words = (text: string) => text.match(/[\p{L}\p{N}_]+|\s+|[^\p{L}\p{N}_\s]/gu) ?? [];

/**
 * What differs between two versions of a line.
 *
 * @returns The parts only the old one has and the parts only the new one
 *   has; null when they have too little in common to be the same line.
 */
export function within(before: string, after: string): [Span[], Span[]] | null {
	const [a, b] = [words(before), words(after)];
	if (!a.length || !b.length || a.length > WORDS_MAX || b.length > WORDS_MAX) return null;
	const spans: [Span[], Span[]] = [[], []];
	const at = [0, 0];
	let common = 0;
	const add = (side: 0 | 1, length: number) => {
		const last = spans[side].at(-1);
		if (last && last[1] === at[side]) last[1] += length;
		else spans[side].push([at[side], at[side] + length]);
		at[side] += length;
	};
	for (const { kind, text } of diffOf(a, b).lines) {
		if (kind === 'del') add(0, text.length);
		else if (kind === 'add') add(1, text.length);
		else {
			at[0] += text.length;
			at[1] += text.length;
			common += text.trim().length;
		}
	}
	const longer = Math.max(before.replace(/\s/g, '').length, after.replace(/\s/g, '').length);
	return common >= longer * ALIKE ? spans : null;
}

/** For every changed row that has a counterpart, what differs in it. */
export function inside(rows: Row[]): Map<Row, Span[]> {
	const out = new Map<Row, Span[]>();
	for (let i = 0; i < rows.length;) {
		if (rows[i].kind === 'same') {
			i++;
			continue;
		}
		const [gone, came, next] = run(rows, i);
		for (let n = 0; n < Math.min(gone.length, came.length); n++) {
			const spans = within(gone[n].text, came[n].text);
			if (!spans) continue;
			out.set(gone[n], spans[0]);
			out.set(came[n], spans[1]);
		}
		i = next;
	}
	return out;
}

/**
 * Puts marks into highlighted code.
 *
 * @param html - Escaped text with `<span class="hljs-…">` only
 *   (`lib/highlight.ts`), or escaped text alone.
 * @param spans - The parts to mark, by the characters of the text.
 */
export function marked(html: string, spans: Span[]): string {
	if (!spans.length) return html;
	let out = '';
	let at = 0;
	let n = 0;
	for (const [token] of html.matchAll(/<[^>]*>|&[#\w]+;|[^<&]+|&/g)) {
		if (token.startsWith('<')) {
			out += token;
			continue;
		}
		const one = token.startsWith('&') && token.length > 1;
		const length = one ? 1 : token.length;
		for (let i = 0; i < length;) {
			while (n < spans.length && spans[n][1] <= at + i) n++;
			const span = spans[n];
			const on = span !== undefined && span[0] <= at + i;
			const end = Math.min(length, span ? (on ? span[1] : span[0]) - at : length);
			const piece = one ? token : token.slice(i, end);
			out += on ? `<mark>${piece}</mark>` : piece;
			i = Math.max(end, i + 1);
		}
		at += length;
	}
	return out;
}

const signed = (r: Row) => `${r.kind === 'add' ? '+' : r.kind === 'del' ? '-' : ' '}${r.text}`;

/** What came to a file's diff since you looked at it. */
export type Since = {
	/** The rows (`rowKey`) that were not there then. */
	fresh: Set<string>;
	/** Changed lines that were there then and are no more. */
	gone: number;
};

/**
 * Compares a file's diff with the one you looked at.
 *
 * @param seen - The diff as it was.
 * @param current - The diff as it is.
 */
export function sinceThen(seen: string, current: string): Since {
	const rows = hunksOf(current).flatMap((h) => h.rows);
	const before = hunksOf(seen).flatMap((h) => h.rows);
	const fresh = new Set<string>();
	let gone = 0;
	let i = 0;
	for (const { kind, text } of diffOf(before.map(signed), rows.map(signed)).lines) {
		if (kind === 'del') {
			if (!text.startsWith(' ')) gone++;
			continue;
		}
		const r = rows[i++];
		// NOTE: a line around the change may only have come into view
		if (kind === 'add' && r.kind !== 'same') fresh.add(rowKey(r));
	}
	return { fresh, gone };
}

/** Something you say about a file, or about lines of it. */
export type Remark = {
	id: string;
	path: string;
	/** The first line it is about; null for the whole file. */
	line: number | null;
	/** Which side the line's number is of. */
	side: 'now' | 'old';
	/** The first line's number before, for lines that nothing had changed and
	 * the diff does not have: they were shown from around it. */
	old?: number;
	/** The lines it is about, as they were when you wrote it. */
	code: string;
	text: string;
	at: number;
	/** Git's id of the file's content then; null when it has none. */
	version?: string | null;
	/** When it went to Claude. */
	sent: number | null;
};

/**
 * Where a remark's lines are now: at their number, or moved.
 *
 * @returns The number of the last of them, under which the remark stands;
 *   null when they are not in the diff any more, or were changed.
 */
export function placeOf(
	remark: Pick<Remark, 'line' | 'side' | 'code'>,
	rows: Row[]
): number | null {
	if (remark.line === null) return null;
	const side = rows.filter((r) => r[remark.side] !== null);
	const code = remark.code.split('\n');
	let best: number | null = null;
	for (let i = 0; i + code.length <= side.length; i++) {
		if (!code.every((text, n) => side[i + n].text === text)) continue;
		const at = side[i][remark.side]!;
		if (best === null || Math.abs(at - remark.line) < Math.abs(best - remark.line)) best = at;
	}
	return best === null ? null : best + code.length - 1;
}
