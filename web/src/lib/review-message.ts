// A review as a part of a message to Claude, and read back out of one. Like
// an attachment it travels in the prompt's text and the panel shows it as a
// card (`ReviewCard`): your own words stay apart from it. Every file goes
// with the version you read (git's id of its content), so Claude can tell
// whether it changed since. Plain functions, no DOM.

import { nowOf } from './review-around.ts';
import { hunksOf, placeOf, type Remark } from './review.ts';

/** What a remark is about, against the file as it is now. */
export type Standing =
	/** Its lines are there as you read them. */
	| 'holds'
	/** It is about the whole file, which is another now. */
	| 'changed'
	/** Its lines were changed or taken away: it may be dealt with. */
	| 'gone'
	/** The file was not read, or its part of the diff was cut off. */
	| 'unknown';

/** A worktree's changes as read at a moment. */
export type Now = {
	base: string;
	/** Each file's diff, by its path. */
	diffs: Record<string, string>;
	/** Changed files the diff was too long to have. */
	cut?: string[];
	at: number;
};

/** The id git gives the content a file's diff ends in, abbreviated. */
export function versionOf(diff: string | undefined): string | null {
	const id = /^index [0-9a-f]+\.\.([0-9a-f]+)/m.exec(diff ?? '')?.[1].slice(0, 8) ?? null;
	return id && /[^0]/.test(id) ? id : null;
}

const lengthOf = (r: Remark) => r.code.split('\n').length;

/** How a remark stands now, and the first line it is about now. */
export function standingOf(r: Remark, now: Now | null): { is: Standing; line: number | null } {
	if (!now || now.cut?.includes(r.path)) return { is: 'unknown', line: r.line };
	const diff = now.diffs[r.path];
	if (r.line === null) {
		const is = versionOf(diff) ?? '';
		// NOTE: git makes the ids longer as a repository grows
		const same = !r.version || (is && (is.startsWith(r.version) || r.version.startsWith(is)));
		return { is: same ? 'holds' : 'changed', line: null };
	}
	const rows = hunksOf(diff ?? '').flatMap((h) => h.rows);
	if (r.old !== undefined) {
		const end = r.old + lengthOf(r) - 1;
		const [from, to] = [nowOf(r.old, rows), nowOf(end, rows)];
		const went = rows.some((x) => x.kind === 'del' && x.old! >= r.old! && x.old! <= end);
		return went || to - from !== end - r.old
			? { is: 'gone', line: r.line }
			: { is: 'holds', line: from };
	}
	const last = placeOf(r, rows);
	return last === null
		? { is: 'gone', line: r.line }
		: { is: 'holds', line: last - lengthOf(r) + 1 };
}

const two = (n: number) => String(n).padStart(2, '0');
const clock = (at: number) => {
	const d = new Date(at);
	return `${two(d.getHours())}:${two(d.getMinutes())}`;
};
/** A moment with its distance from UTC: the machine may be elsewhere. */
export function stampOf(at: number): string {
	const d = new Date(at);
	const off = -d.getTimezoneOffset();
	const zone = `${off < 0 ? '-' : '+'}${two(Math.floor(Math.abs(off) / 60))}:${two(Math.abs(off) % 60)}`;
	return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}T${clock(at)}:${two(d.getSeconds())}${zone}`;
}

const attribute = (text: string) =>
	text.replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('\n', ' ');
const unattribute = (text: string) => text.replaceAll('&quot;', '"').replaceAll('&amp;', '&');

const HOW =
	'The id after a file is the version I read. If `git hash-object <file>` does not start with it, the file changed after that: look first whether the remark still holds.';

export type Reviewed = {
	/** The worktree's name and its directory. */
	name: string;
	path: string;
	remarks: Remark[];
	/** Its changes as last read; null when they never were. */
	now: Now | null;
};

/** By file, then by line: the order they are numbered in. */
export const inOrder = (remarks: Remark[]): Remark[] =>
	[...remarks].sort((a, b) => a.path.localeCompare(b.path) || (a.line ?? 0) - (b.line ?? 0));

/**
 * The remarks as the part of a message Claude reads.
 *
 * @param quoted - Lines of code quoted with each remark at most.
 */
export function reviewMessage({ name, path, remarks, now }: Reviewed, quoted = 8): string {
	const out: string[] = [];
	let file = '';
	inOrder(remarks).forEach((r, i) => {
		if (r.path !== file) {
			file = r.path;
			const version = now ? versionOf(now.diffs[file]) : null;
			const lost =
				now && !(file in now.diffs) && !now.cut?.includes(file)
					? ' (no longer among the changes)'
					: '';
			out.push(`${file}${version ? ` @ ${version}` : lost}`, '');
		}
		const { is, line } = standingOf(r, now);
		const then = `${r.version ? `as of ${r.version}, ` : ''}${clock(r.at)}`;
		const last = line === null ? null : line + lengthOf(r) - 1;
		const where =
			line === null ? 'The whole file' : line === last ? `Line ${line}` : `Lines ${line}-${last}`;
		const notes = [
			r.side === 'old' && line !== null ? 'which you removed' : '',
			is === 'gone' ? `${then}; changed since, so this may be settled` : '',
			is === 'changed' ? `${then}; the file changed since` : '',
			is === 'unknown' ? then : ''
		].filter(Boolean);
		out.push(`${i + 1}. ${[where, ...notes].join(', ')}`);
		if (line !== null) {
			const code = r.code.split('\n');
			out.push(...code.slice(0, quoted).map((l) => `   > ${l}`.trimEnd()));
			if (code.length > quoted) out.push('   > …');
		}
		out.push(
			'',
			...r.text
				.trim()
				.split('\n')
				.map((l) => `   ${l}`.trimEnd()),
			''
		);
	});
	const about = [`of="${attribute(name)}"`, `at="${attribute(path)}"`];
	// NOTE: when the files were read, not when it is sent: the machine may be away
	if (now) about.push(`base="${now.base}"`, `read="${stampOf(now.at)}"`);
	return `<ccdash-review ${about.join(' ')}>\n${HOW}\n\n${out.join('\n')}</ccdash-review>`;
}

/** A remark as it was sent. */
export type SentRemark = {
	n: number;
	file: string;
	version: string | null;
	/** Its lines, from and to; null for the whole file. */
	lines: [number, number] | null;
	/** What was said about the place: removed, changed since. */
	note: string;
	code: string;
	text: string;
};
export type SentReview = {
	name: string;
	path: string;
	read: number | null;
	remarks: SentRemark[];
};

// NOTE: what is quoted or said is indented, so neither ends it early
const REVIEW = /<ccdash-review ([^\n]*)>\n([\s\S]*?)\n?^<\/ccdash-review>/gm;

/** Takes the reviews out of a prompt: the words, and what was reviewed. */
export function takeReviews(text: string): { text: string; reviews: SentReview[] } {
	const reviews: SentReview[] = [];
	const rest = text.replace(REVIEW, (_, about: string, body: string) => {
		const of = (name: string) =>
			unattribute(new RegExp(`\\b${name}="([^"]*)"`).exec(about)?.[1] ?? '');
		const read = Date.parse(of('read'));
		reviews.push({
			name: of('of'),
			path: of('at'),
			read: Number.isNaN(read) ? null : read,
			remarks: remarksIn(body)
		});
		return '';
	});
	return reviews.length ? { text: rest.trim(), reviews } : { text, reviews };
}

function remarksIn(body: string): SentRemark[] {
	const out: (SentRemark & { quoting: boolean })[] = [];
	let file = '';
	let version: string | null = null;
	for (const line of body.split('\n')) {
		const head = /^(\d+)\. (The whole file|Lines? (\d+)(?:-(\d+))?)(?:, (.*))?$/.exec(line);
		const last = out.at(-1);
		if (head) {
			const from = head[3] ? Number(head[3]) : null;
			out.push({
				n: Number(head[1]),
				file,
				version,
				lines: from === null ? null : [from, Number(head[4] ?? from)],
				note: head[5] ?? '',
				code: '',
				text: '',
				quoting: true
			});
		} else if (last?.quoting && /^ {3}>/.test(line)) last.code += `${line.slice(5)}\n`;
		// NOTE: a file's line stands at the edge; so does what a machine made of a recording
		else if (/^[^\s[]/.test(line) && line !== HOW) {
			const named = /^(.*?)(?: @ ([0-9a-f]{7,})| \(no longer among the changes\))?$/.exec(line)!;
			[file, version] = [named[1], named[2] ?? null];
		} else if (last && line !== HOW) {
			last.quoting = false;
			last.text += `${line.replace(/^ {3}/, '')}\n`;
		}
	}
	return out.map((r) => ({
		n: r.n,
		file: r.file,
		version: r.version,
		lines: r.lines,
		note: r.note,
		code: r.code.replace(/\n$/, ''),
		text: r.text.trim()
	}));
}

/** A review in one line, where a prompt is only hinted at. */
export const reviewHint = (r: SentReview) =>
	`(review of ${r.name}: ${r.remarks.length} ${r.remarks.length === 1 ? 'remark' : 'remarks'})`;

/** A prompt's words, with each review as a hint of it. */
export function hinted(text: string): string {
	if (!text.includes('<ccdash-review ')) return text;
	const { text: words, reviews } = takeReviews(text);
	return [words, ...reviews.map(reviewHint)].filter(Boolean).join(' ');
}

/** A prompt to use again: its words, or what was reviewed where it had none. */
export const inWords = <T extends { text: string }>(p: T): T => {
	const { text, reviews } = takeReviews(p.text);
	return reviews.length ? { ...p, text: text || reviews.map(reviewHint).join(' ') } : p;
};
/** Prompts to use again, without those that were only a review. */
export const wordsOf = <T extends { text: string }>(prompts: T[]): T[] =>
	prompts.map((p) => ({ ...p, text: takeReviews(p.text).text })).filter((p) => p.text);
