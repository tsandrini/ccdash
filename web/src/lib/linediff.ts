// The difference between two texts as lines, and between two sets of
// files as one unified diff per file: what the panel shows before a draft
// of an instruction or a skill is published. Plain functions, no DOM. The
// diff text is what `git diff` prints, so the panel's `CodeBlock` colours
// it as it does a worktree's.

/** One line of a difference: in both texts, only in the first, only in the second. */
export type DiffLine = { kind: 'same' | 'del' | 'add'; text: string };

/** A file of a version, as the API has it. */
export type DiffSource = {
	path: string;
	content: string;
	encoding: 'text' | 'base64';
	executable: boolean;
};

/** What became of one path between two versions. */
export type FileDiff = {
	path: string;
	status: 'added' | 'removed' | 'changed' | 'same';
	/** Lines only the newer version has, and lines only the older one has. */
	added: number;
	removed: number;
	/** Not text on one side: `text` says the sizes, there are no lines. */
	binary: boolean;
	/** The unified diff of the file; empty for a file that is the same. */
	text: string;
	/** Characters that draw nothing, pass for a space or turn the text
	 * around, in the lines that are new: they are written out in `text`
	 * (`⟨U+202E⟩`). */
	hidden: number;
	/** More lines differ than the search follows (`MAX_EDITS`): `text` is
	 * the whole middle removed and added again, not line by line. */
	coarse: boolean;
};

/** Changed lines above which the search stops and the middle of the two
 * texts is given as all removed, then all added: the search keeps a row
 * of numbers per changed line, so its memory grows with the square. */
export const MAX_EDITS = 1500;

/** The marker git prints under a last line that no newline ends. */
const NO_NEWLINE = '\n\\ No newline at end of file';

/**
 * The lines of `text`. A last line that no newline ends carries git's
 * marker, so that it differs from the same line with one.
 */
export function linesOf(text: string): string[] {
	if (!text) return [];
	const lines = text.split('\n');
	if (text.endsWith('\n')) lines.pop();
	else lines[lines.length - 1] += NO_NEWLINE;
	return lines;
}

/** The shortest edit between `a` and `b` (Myers), or null above `MAX_EDITS`. */
function shortest(a: string[], b: string[]): DiffLine[] | null {
	const n = a.length;
	const m = b.length;
	const max = Math.min(n + m, MAX_EDITS);
	const offset = max + 1;
	const v = new Int32Array(2 * max + 3);
	// per round d: v[-d-1 ..= d+1] as it was before the round
	const trace: Int32Array[] = [];
	let found = false;
	for (let d = 0; d <= max && !found; d++) {
		trace.push(v.slice(offset - d - 1, offset + d + 2));
		for (let k = -d; k <= d; k += 2) {
			const down = k === -d || (k !== d && v[offset + k - 1] < v[offset + k + 1]);
			let x = down ? v[offset + k + 1] : v[offset + k - 1] + 1;
			let y = x - k;
			while (x < n && y < m && a[x] === b[y]) {
				x++;
				y++;
			}
			v[offset + k] = x;
			if (x >= n && y >= m) {
				found = true;
				break;
			}
		}
	}
	if (!found) return null;
	const out: DiffLine[] = [];
	let x = n;
	let y = m;
	for (let d = trace.length - 1; d >= 0; d--) {
		const row = trace[d];
		const at = (k: number) => row[k + d + 1];
		const k = x - y;
		const down = k === -d || (k !== d && at(k - 1) < at(k + 1));
		const prevK = down ? k + 1 : k - 1;
		const prevX = at(prevK);
		const prevY = prevX - prevK;
		while (x > prevX && y > prevY) {
			out.push({ kind: 'same', text: a[x - 1] });
			x--;
			y--;
		}
		if (d > 0) {
			if (down) out.push({ kind: 'add', text: b[prevY] });
			else out.push({ kind: 'del', text: a[prevX] });
		}
		x = prevX;
		y = prevY;
	}
	return out.reverse();
}

/**
 * The difference between two lists of lines: what is the same at both
 * ends first, the shortest edit of what is between. Where more than
 * `MAX_EDITS` lines differ, the middle is all of `a` removed, then all of
 * `b` added, and `coarse` says so.
 */
export function diffOf(a: string[], b: string[]): { lines: DiffLine[]; coarse: boolean } {
	let head = 0;
	while (head < a.length && head < b.length && a[head] === b[head]) head++;
	let tail = 0;
	while (
		tail < a.length - head &&
		tail < b.length - head &&
		a[a.length - 1 - tail] === b[b.length - 1 - tail]
	)
		tail++;
	const midA = a.slice(head, a.length - tail);
	const midB = b.slice(head, b.length - tail);
	const same = (text: string): DiffLine => ({ kind: 'same', text });
	const fine = shortest(midA, midB);
	const middle = fine ?? [
		...midA.map((text): DiffLine => ({ kind: 'del', text })),
		...midB.map((text): DiffLine => ({ kind: 'add', text }))
	];
	return {
		lines: [...a.slice(0, head).map(same), ...middle, ...a.slice(a.length - tail).map(same)],
		coarse: fine === null
	};
}

/** The lines of `diffOf`. */
export const diffLines = (a: string[], b: string[]): DiffLine[] => diffOf(a, b).lines;

const FORMAT = /\p{Cf}/u;
/** What an emoji's selector (U+FE0F) follows where it is ordinary. */
const PICTURE = /\p{Extended_Pictographic}|[0-9#*]/u;

/**
 * Whether a reader does not see `c`, or takes it for a plain space: a
 * format character (the ones that turn the direction, the zero-width
 * ones), one of the tag block, a variation selector, a blank letter, a
 * space that is not the space, a line or paragraph separator, or a
 * control other than tab and the line feed. A carriage return counts: it
 * ends a line for some readers and not for others.
 *
 * @param c - One character.
 * @param before - The character before it; an emoji's selector behind a
 *   sign it applies to is ordinary.
 */
function unseen(c: string, before: string): boolean {
	const code = c.codePointAt(0) ?? 0;
	if (code === 0x09 || code === 0x0a) return false;
	if (code === 0xfe0f) return !PICTURE.test(before);
	return (
		code < 0x20 ||
		(code >= 0x7f && code <= 0xa0) ||
		code === 0x034f ||
		code === 0x115f ||
		code === 0x1160 ||
		code === 0x1680 ||
		(code >= 0x2000 && code <= 0x200a) ||
		code === 0x2028 ||
		code === 0x2029 ||
		code === 0x202f ||
		code === 0x205f ||
		code === 0x2800 ||
		code === 0x3164 ||
		code === 0xffa0 ||
		(code >= 0xfe00 && code <= 0xfe0e) ||
		(code >= 0xe0000 && code <= 0xe007f) ||
		(code >= 0xe0100 && code <= 0xe01ef) ||
		FORMAT.test(c)
	);
}

/** How many characters of `text` a reader does not see (`unseen`). */
export function hiddenIn(text: string): number {
	let count = 0;
	let before = '';
	for (const c of text) {
		if (unseen(c, before)) count++;
		before = c;
	}
	return count;
}

/** `text` with every character a reader does not see written out (`⟨U+200B⟩`). */
export function reveal(text: string): string {
	let out = '';
	let before = '';
	for (const c of text) {
		out += unseen(c, before)
			? `⟨U+${(c.codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, '0')}⟩`
			: c;
		before = c;
	}
	return out;
}

const PREFIX = { same: ' ', del: '-', add: '+' } as const;

/**
 * The hunks of a difference as `git diff` prints them, `context` lines
 * around each change; empty when nothing differs.
 */
export function hunks(lines: DiffLine[], context = 3): string {
	const changed = lines.flatMap((line, i) => (line.kind === 'same' ? [] : [i]));
	if (!changed.length) return '';
	// first and last line of each hunk: changes closer than twice the context are one
	const spans: [number, number][] = [];
	for (const i of changed) {
		const last = spans.at(-1);
		if (last && i - last[1] <= 2 * context) last[1] = i;
		else spans.push([i, i]);
	}
	// the line of each text every line of the difference stands at
	const before: number[] = [];
	const after: number[] = [];
	let x = 0;
	let y = 0;
	for (const line of lines) {
		before.push(x);
		after.push(y);
		if (line.kind !== 'add') x++;
		if (line.kind !== 'del') y++;
	}
	const out: string[] = [];
	for (const [first, last] of spans) {
		const from = Math.max(0, first - context);
		const to = Math.min(lines.length - 1, last + context);
		const part = lines.slice(from, to + 1);
		const countA = part.filter((line) => line.kind !== 'add').length;
		const countB = part.filter((line) => line.kind !== 'del').length;
		// NOTE: git names the line before an empty range
		const startA = countA ? before[from] + 1 : before[from];
		const startB = countB ? after[from] + 1 : after[from];
		out.push(`@@ -${startA},${countA} +${startB},${countB} @@`);
		for (const line of part) out.push(PREFIX[line.kind] + reveal(line.text));
	}
	return out.join('\n');
}

/** The size in bytes of what `base64` holds. */
function bytesOf(base64: string): number {
	const clean = base64.replace(/[^A-Za-z0-9+/_-]/g, '');
	return Math.floor((clean.length * 3) / 4);
}

/** The size of a file as its diff says it. */
function sizeOf(file: DiffSource): string {
	const bytes =
		file.encoding === 'base64'
			? bytesOf(file.content)
			: new TextEncoder().encode(file.content).length;
	return `${bytes} bytes`;
}

const mode = (file: DiffSource) => (file.executable ? '100755' : '100644');

/** One path between two versions; either side may lack it. */
function fileDiff(
	path: string,
	old: DiffSource | undefined,
	now: DiffSource | undefined
): FileDiff {
	const status = !old ? 'added' : !now ? 'removed' : 'changed';
	const head: string[] = [];
	if (!old && now) head.push(`new file mode ${mode(now)}`);
	else if (old && !now) head.push(`deleted file mode ${mode(old)}`);
	else if (old && now && old.executable !== now.executable)
		head.push(`old mode ${mode(old)}`, `new mode ${mode(now)}`);
	const binary = old?.encoding === 'base64' || now?.encoding === 'base64';
	const base = { path, binary, added: 0, removed: 0, hidden: 0, coarse: false };
	if (binary) {
		if (old && now && old.content === now.content && old.encoding === now.encoding) {
			if (!head.length) return { ...base, status: 'same', text: '' };
			return { ...base, status, text: head.join('\n') };
		}
		const sizes = [old, now].map((file) => (file ? sizeOf(file) : 'nothing')).join(' → ');
		head.push(`Binary file, ${sizes}`);
		return { ...base, status, text: head.join('\n') };
	}
	const { lines, coarse } = diffOf(linesOf(old?.content ?? ''), linesOf(now?.content ?? ''));
	const body = hunks(lines);
	if (!body && !head.length) return { ...base, status: 'same', text: '' };
	if (body)
		head.push(`--- ${old ? `a/${path}` : '/dev/null'}`, `+++ ${now ? `b/${path}` : '/dev/null'}`);
	const count = (kind: DiffLine['kind']) => lines.filter((line) => line.kind === kind).length;
	return {
		...base,
		status,
		added: count('add'),
		removed: count('del'),
		hidden: lines.reduce((sum, line) => sum + (line.kind === 'add' ? hiddenIn(line.text) : 0), 0),
		coarse,
		text: [...head, ...(body ? [body] : [])].join('\n')
	};
}

/**
 * What differs between the files of two versions, by path: every file of
 * either, the ones that are the same too (`status`), so that a reader
 * sees what a version leaves as it was. With `before` empty every file
 * is new.
 */
export function versionDiff(before: DiffSource[], after: DiffSource[]): FileDiff[] {
	const old = new Map(before.map((file) => [file.path, file]));
	const now = new Map(after.map((file) => [file.path, file]));
	const paths = [...new Set([...old.keys(), ...now.keys()])].sort();
	return paths.map((path) => fileDiff(path, old.get(path), now.get(path)));
}
