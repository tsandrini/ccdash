// What a step came to, in a word or two at the end of its line, and how
// what it printed is to be read: as a diff, as JSON, as plain lines with
// what failed and what passed in colour.

import type { Item } from './api/types';

export type Tool = Extract<Item, { kind: 'tool' }>;
export type Tone = 'good' | 'bad' | 'plain';
export type Outcome = { text: string; tone: Tone };

// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-9;?]*[A-Za-z]/g;
export const plainText = (text: string) => text.replace(ANSI, '');

const count = (n: number, one: string, many = `${one}s`) =>
	`${n.toLocaleString('en-US')} ${n === 1 ? one : many}`;
const lines = (text: string) => text.replace(/\n+$/, '').split('\n');
const sum = (text: string, pattern: RegExp) =>
	[...text.matchAll(pattern)].reduce((n, m) => n + Number(m[1]), 0);

/** What a run of tests says of itself, whoever ran them. */
function tests(printed: string): Outcome | null {
	// NOTE: vitest and jest count their files on a line of their own
	const text = printed.replace(/^\s*(?:Test Files|Test Suites|Snapshots)\b.*$/gm, '');
	const passed = sum(text, /\b(\d+) (?:passed|passing)\b/g) || sum(text, /^ℹ pass (\d+)/gm);
	const failed = sum(text, /\b(\d+) (?:failed|failing)\b/g) || sum(text, /^ℹ fail (\d+)/gm);
	if (!passed && !failed) return null;
	return failed
		? { text: `${failed} failed, ${passed} passed`, tone: 'bad' }
		: { text: `${passed.toLocaleString('en-US')} passed`, tone: 'good' };
}

/** A line short enough to stand at the end of another. */
const short = (line: string, max = 44) => {
	const text = line.trim().replace(/\s+/g, ' ');
	return text.length > max ? `${text.slice(0, max - 1)}…` : text;
};

/**
 * What a call came to.
 *
 * @param t - The call with what it returned.
 * @returns Null when there is nothing to say that its line does not.
 */
export function outcome(t: Tool): Outcome | null {
	const text = plainText(t.output ?? '').trim();
	const all = text ? lines(text) : [];
	if (!t.ok) {
		const code = text.match(/^Exit code (\d+)/)?.[1];
		const why = all.find((l) => /error|fail|not found|denied/i.test(l) && !/^Exit code/.test(l));
		return { text: why ? short(why) : code ? `exit ${code}` : 'failed', tone: 'bad' };
	}
	if (!text) return null;
	if (t.name === 'Edit' || t.name === 'MultiEdit' || t.name === 'Write') {
		const added = all.filter((l) => l.startsWith('+')).length;
		const removed = all.filter((l) => l.startsWith('-')).length;
		return added || removed ? { text: `+${added} −${removed}`, tone: 'plain' } : null;
	}
	if (t.name === 'Read') return { text: count(all.length, 'line'), tone: 'plain' };
	const tool = t.name.split('__').at(-1) ?? t.name;
	if (tool === 'recall') {
		const notes = text.match(/^(\d+) notes?\b/)?.[1];
		return { text: notes ? count(Number(notes), 'note') : 'read a note', tone: 'plain' };
	}
	if (t.name === 'Bash') {
		const ran = tests(text);
		if (ran) return ran;
		const stat = text.match(
			/(\d+) files? changed(?:, (\d+) insertions?\(\+\))?(?:, (\d+) deletions?\(-\))?/
		);
		if (stat)
			return {
				text: `${count(Number(stat[1]), 'file')} +${stat[2] ?? 0} −${stat[3] ?? 0}`,
				tone: 'plain'
			};
	}
	if (all.length === 1) return { text: short(all[0]), tone: 'plain' };
	return { text: count(all.length, 'line'), tone: 'plain' };
}

/** The command without the `cd` it starts with: the same one, step after step. */
export const bare = (command: string) => command.replace(/^cd \S+\s*(?:;|&&)\s*/, '');

/** The language of what a call printed, when that is one file and nothing else. */
export function langOf(t: Tool): string | null {
	const command = bare(t.command ?? t.summary ?? '').trim();
	const file =
		t.name === 'Read'
			? t.summary
			: command.match(
					/^(?:cat|head|tail|sed)(?: +-\S+)*(?: +(?:'[^']*'|"[^"]*"|\d+(?:,\d+)?p?))* +([^\s;|&<>]+)$/
				)?.[1];
	return file?.replace(/['"]/g, '').match(/\.(\w{1,6})$/)?.[1] ?? null;
}

/** Read's line numbers, off what is to be coloured. */
export const unnumbered = (text: string) => text.replace(/^ *\d+[\t→]/gm, '');

export type Shape = 'diff' | 'json' | 'code' | 'lines';

/** How what a call printed is laid out. */
export function shape(t: Tool): Shape {
	const text = plainText(t.output ?? '').trimStart();
	if (/^(diff --git|@@ -|--- \S+\n\+\+\+ )/m.test(text.slice(0, 4000)) || t.name === 'Edit')
		return 'diff';
	if (/^[[{]/.test(text)) {
		try {
			JSON.parse(text);
			return 'json';
		} catch {
			// a log that begins with a bracket
		}
	}
	return langOf(t) ? 'code' : 'lines';
}

export type LineTone = 'good' | 'bad' | 'warn' | 'dim' | 'head' | 'add' | 'del' | 'hunk' | '';

/** What a line of output is, for its colour. */
export function lineTone(line: string, as: Shape): LineTone {
	if (as === 'diff') {
		if (/^(diff --git|index |--- |\+\+\+ |new file|deleted file|similarity|rename )/.test(line))
			return 'head';
		if (line.startsWith('@@')) return 'hunk';
		if (line.startsWith('+')) return 'add';
		if (line.startsWith('-')) return 'del';
		return '';
	}
	if (
		/(^|[\s[(])(error|failed|failure|fatal|panicked|traceback|exception)\b[\s:[\]]?/i.test(line) &&
		!/\b0 (failed|errors?)\b/i.test(line)
	)
		return 'bad';
	if (/^\s*(✗|✖|×|FAIL\b)/.test(line)) return 'bad';
	if (/\b(warning|warn|deprecated)\b/i.test(line)) return 'warn';
	if (/^\s*(✓|✔|ok\b|PASS\b)|\.\.\. ok$|\b[1-9]\d* passed\b|^\s*Finished\b/.test(line))
		return 'good';
	if (
		/^\s*(Compiling|Checking|Downloading|Downloaded|Building|copying path|Resolving)\b/.test(line)
	)
		return 'dim';
	if (/^(={2,}|-{3,}|#{1,3} |\*\*\*)/.test(line)) return 'head';
	return '';
}

export type Piece = {
	text: string;
	note?: string;
	path?: string;
	url?: string;
	code?: boolean;
	bold?: boolean;
};

/** Whether what a call returned is a text to read (a plugin's Markdown). */
export const isProse = (t: Tool) => t.name.startsWith('mcp__') && !/playwright/.test(t.name);

const LINKS =
	/`([a-z0-9][a-z0-9-]*--[a-z0-9][a-z0-9._-]*)`|(https?:\/\/[^\s)>\]"'`]+)|((?:[\w.@-]+\/)+[\w.@-]+\.\w{1,6}(?::\d+)?)/g;
/** The same, and what Markdown marks in a line. */
const MARKED = new RegExp(`${LINKS.source}|\`([^\`]+)\`|\\*\\*(.+?)\\*\\*`, 'g');

/** A line in pieces: notes, addresses and files in it can be opened. */
export function pieces(line: string, prose = false): Piece[] {
	const out: Piece[] = [];
	let from = 0;
	for (const m of line.matchAll(prose ? MARKED : LINKS)) {
		if (m.index > from) out.push({ text: line.slice(from, m.index) });
		if (m[1]) out.push({ text: m[1], note: m[1] });
		else if (m[2]) out.push({ text: m[2], url: m[2] });
		else if (m[3]) out.push({ text: m[3], path: m[3] });
		else if (m[4]) out.push({ text: m[4], code: true });
		else out.push({ text: m[5], bold: true });
		from = m.index + m[0].length;
	}
	if (from < line.length) out.push({ text: line.slice(from) });
	return out;
}
