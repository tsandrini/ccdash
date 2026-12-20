import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	MAX_EDITS,
	diffLines,
	diffOf,
	hiddenIn,
	hunks,
	linesOf,
	reveal,
	versionDiff,
	type DiffLine,
	type DiffSource
} from './linediff.ts';

const text = (path: string, content: string, executable = false): DiffSource => ({
	path,
	content,
	encoding: 'text',
	executable
});

/** The difference as one string a line: ` a`, `-b`, `+c`. */
const short = (lines: DiffLine[]) =>
	lines.map((l) => ({ same: ' ', del: '-', add: '+' })[l.kind] + l.text);

/** Both texts rebuilt from a difference. */
function rebuilt(lines: DiffLine[]): [string[], string[]] {
	return [
		lines.filter((l) => l.kind !== 'add').map((l) => l.text),
		lines.filter((l) => l.kind !== 'del').map((l) => l.text)
	];
}

test('a text is its lines, and a last line without a newline is marked', () => {
	assert.deepEqual(linesOf(''), []);
	assert.deepEqual(linesOf('a\nb\n'), ['a', 'b']);
	assert.deepEqual(linesOf('a\n\n'), ['a', '']);
	assert.deepEqual(linesOf('a\nb'), ['a', 'b\n\\ No newline at end of file']);
});

test('the same lines differ in nothing', () => {
	const lines = diffLines(['a', 'b'], ['a', 'b']);
	assert.deepEqual(short(lines), [' a', ' b']);
	assert.equal(hunks(lines), '');
});

test('a line changed in the middle is one removed and one added', () => {
	assert.deepEqual(short(diffLines(['a', 'b', 'c'], ['a', 'x', 'c'])), [' a', '-b', '+x', ' c']);
});

test('lines added at either end, and to or from nothing', () => {
	assert.deepEqual(short(diffLines(['b'], ['a', 'b', 'c'])), ['+a', ' b', '+c']);
	assert.deepEqual(short(diffLines([], ['a', 'b'])), ['+a', '+b']);
	assert.deepEqual(short(diffLines(['a', 'b'], [])), ['-a', '-b']);
	assert.deepEqual(short(diffLines([], [])), []);
});

test('the edit is the shortest: a moved block is not a rewrite', () => {
	const a = ['one', 'two', 'three', 'four', 'five', 'six'];
	const b = ['one', 'three', 'four', 'two', 'five', 'six'];
	const lines = diffLines(a, b);
	assert.equal(lines.filter((l) => l.kind !== 'same').length, 2);
	assert.deepEqual(rebuilt(lines), [a, b]);
});

test('any two texts are rebuilt from their difference', () => {
	// a fixed pseudo-random walk, so that a failure repeats
	let seed = 7;
	const next = (n: number) => {
		seed = (seed * 1103515245 + 12345) % 2147483648;
		return seed % n;
	};
	for (let round = 0; round < 200; round++) {
		const a = Array.from({ length: next(30) }, () => `l${next(6)}`);
		const b = Array.from({ length: next(30) }, () => `l${next(6)}`);
		const lines = diffLines(a, b);
		assert.deepEqual(rebuilt(lines), [a, b], `round ${round}`);
	}
});

test('above the limit the middle is all removed, then all added, the ends stay, and it is said', () => {
	const a = ['head', ...Array.from({ length: MAX_EDITS }, (_, i) => `a${i}`), 'tail'];
	const b = ['head', ...Array.from({ length: MAX_EDITS }, (_, i) => `b${i}`), 'tail'];
	const { lines, coarse } = diffOf(a, b);
	assert.equal(coarse, true);
	assert.equal(diffOf(['a', 'b'], ['a', 'c']).coarse, false);
	const [file] = versionDiff([text('big.md', a.join('\n'))], [text('big.md', b.join('\n'))]);
	assert.equal(file.coarse, true);
	assert.deepEqual(rebuilt(lines), [a, b]);
	assert.equal(lines[0].kind, 'same');
	assert.equal(lines.at(-1)?.kind, 'same');
	assert.equal(lines[1].kind, 'del');
	assert.equal(lines[MAX_EDITS + 1].kind, 'add');
});

test('a difference under the limit in long texts is still found', () => {
	const a = Array.from({ length: 5000 }, (_, i) => `line ${i}`);
	const b = a.filter((_, i) => i % 50 !== 0);
	const lines = diffLines(a, b);
	assert.equal(lines.filter((l) => l.kind === 'del').length, 100);
	assert.equal(lines.filter((l) => l.kind === 'add').length, 0);
});

/**
 * A unified diff applied to `a` as a strict reader applies it: every
 * header's starts and counts are held to, every old line must be there.
 */
function applied(a: string[], patch: string): string[] {
	const out: string[] = [];
	const rows = patch ? patch.split('\n') : [];
	let at = 0;
	let i = 0;
	while (i < rows.length) {
		const head = /^@@ -(\d+),(\d+) \+(\d+),(\d+) @@$/.exec(rows[i]);
		assert.ok(head, `a hunk header: ${rows[i]}`);
		const [startA, countA, startB, countB] = head.slice(1).map(Number);
		const first = countA ? startA - 1 : startA;
		assert.ok(first >= at, 'hunks come in order and do not overlap');
		out.push(...a.slice(at, first));
		at = first;
		assert.equal(out.length, countB ? startB - 1 : startB, 'the new text is where the header says');
		let [seenA, seenB] = [0, 0];
		for (i++; i < rows.length && !rows[i].startsWith('@@'); i++) {
			const [mark, line] = [rows[i][0], rows[i].slice(1)];
			if (mark !== '+') {
				assert.equal(a[at++], line, 'a line of the old text');
				seenA++;
			}
			if (mark !== '-') {
				out.push(line);
				seenB++;
			}
		}
		assert.deepEqual([seenA, seenB], [countA, countB], 'the counts of the header');
	}
	return [...out, ...a.slice(at)];
}

test('the hunks of any two texts, applied to the first, give the second', () => {
	let seed = 11;
	const next = (n: number) => {
		seed = (seed * 1103515245 + 12345) % 2147483648;
		return seed % n;
	};
	for (let round = 0; round < 400; round++) {
		// long runs of the same lines with a few changes, so that hunks split and join
		const a = Array.from({ length: next(60) }, (_, i) => `line ${i % 9}`);
		const b = a.flatMap((line) => {
			const roll = next(12);
			return roll === 0
				? []
				: roll === 1
					? [line, `new ${next(4)}`]
					: roll === 2
						? ['other']
						: [line];
		});
		assert.deepEqual(applied(a, hunks(diffLines(a, b))), b, `round ${round}`);
	}
});

test('hunks are numbered as git numbers them, with three lines around', () => {
	const a = Array.from({ length: 10 }, (_, i) => `l${i + 1}`);
	const b = [...a];
	b[4] = 'changed';
	assert.equal(
		hunks(diffLines(a, b)),
		['@@ -2,7 +2,7 @@', ' l2', ' l3', ' l4', '-l5', '+changed', ' l6', ' l7', ' l8'].join('\n')
	);
});

test('changes close to one another share a hunk, far ones do not', () => {
	const a = Array.from({ length: 30 }, (_, i) => `l${i + 1}`);
	const near = [...a];
	near[2] = 'x';
	near[8] = 'y';
	assert.equal(hunks(diffLines(a, near)).match(/^@@/gm)?.length, 1);
	const far = [...a];
	far[2] = 'x';
	far[20] = 'y';
	assert.equal(hunks(diffLines(a, far)).match(/^@@/gm)?.length, 2);
});

test('a hunk of a new or an emptied text starts at line 0 on the empty side', () => {
	assert.equal(hunks(diffLines([], ['a', 'b'])), ['@@ -0,0 +1,2 @@', '+a', '+b'].join('\n'));
	assert.equal(hunks(diffLines(['a'], [])), ['@@ -1,1 +0,0 @@', '-a'].join('\n'));
});

test('a newline taken from the last line shows as a change of that line', () => {
	const out = hunks(diffLines(linesOf('a\nb\n'), linesOf('a\nb')));
	assert.equal(
		out,
		['@@ -1,2 +1,2 @@', ' a', '-b', '+b', '\\ No newline at end of file'].join('\n')
	);
});

test('characters a reader does not see are counted and written out', () => {
	assert.equal(hiddenIn('plain text\twith a tab\n'), 0);
	assert.equal(hiddenIn('a\u200Bb\u202Ec'), 2);
	assert.equal(hiddenIn('tag\u{E0041}\u{E0042}'), 2);
	assert.equal(reveal('a\u200Bb'), 'a⟨U+200B⟩b');
	assert.equal(reveal('x\u{E0041}'), 'x⟨U+E0041⟩');
	assert.equal(reveal('bell\u0007'), 'bell⟨U+0007⟩');
	assert.equal(reveal('ordinary é ž 日本'), 'ordinary é ž 日本');
});

test('what passes for a space or for nothing is written out too', () => {
	// a space that is not the space, a blank letter, a braille blank, a joiner, a variation selector
	for (const c of [
		'\u00A0',
		'\u2003',
		'\u202F',
		'\u3164',
		'\u115F',
		'\u2800',
		'\u034F',
		'\uFE00',
		'\u{E0100}'
	]) {
		assert.equal(hiddenIn(`a${c}b`), 1, `U+${c.codePointAt(0)?.toString(16)}`);
	}
	assert.equal(reveal('name:\u00A0other'), 'name:⟨U+00A0⟩other');
	// an emoji's selector behind its sign is ordinary; behind a letter it is not
	assert.equal(hiddenIn('done \u2714\uFE0F and 1\uFE0F\u20E3'), 0);
	assert.equal(reveal('a\uFE0F'), 'a⟨U+FE0F⟩');
});

test('a carriage return is written out, so a change of line ends is seen', () => {
	assert.equal(reveal('# note\rname: other'), '# note⟨U+000D⟩name: other');
	const [file] = versionDiff([text('a.md', 'one\r\ntwo\r\n')], [text('a.md', 'one\ntwo\r\n')]);
	assert.match(file.text, /^-one⟨U\+000D⟩$/m);
	assert.match(file.text, /^\+one$/m);
	assert.match(file.text, /^ two⟨U\+000D⟩$/m);
	assert.deepEqual([file.added, file.removed, file.hidden], [1, 1, 0]);
	const [back] = versionDiff([text('a.md', 'one\n')], [text('a.md', 'one\r\n')]);
	assert.equal(back.hidden, 1);
});

test('a new file is all added, a removed one all removed', () => {
	const [added] = versionDiff([], [text('notes.md', 'one\ntwo\n')]);
	assert.equal(added.status, 'added');
	assert.equal(added.added, 2);
	assert.equal(
		added.text,
		[
			'new file mode 100644',
			'--- /dev/null',
			'+++ b/notes.md',
			'@@ -0,0 +1,2 @@',
			'+one',
			'+two'
		].join('\n')
	);
	const [removed] = versionDiff([text('notes.md', 'one\n')], []);
	assert.equal(removed.status, 'removed');
	assert.equal(removed.removed, 1);
	assert.match(removed.text, /^deleted file mode 100644\n--- a\/notes\.md\n\+\+\+ \/dev\/null\n/);
});

test('every path of either version is there, by path, the same ones marked', () => {
	const before = [text('SKILL.md', 'a\n'), text('scripts/run.sh', 'echo\n', true)];
	const after = [
		text('SKILL.md', 'b\n'),
		text('scripts/run.sh', 'echo\n', true),
		text('extra.md', 'x\n')
	];
	const diff = versionDiff(before, after);
	assert.deepEqual(
		diff.map((f) => [f.path, f.status, f.added, f.removed]),
		[
			['SKILL.md', 'changed', 1, 1],
			['extra.md', 'added', 1, 0],
			['scripts/run.sh', 'same', 0, 0]
		]
	);
	assert.equal(diff[2].text, '');
});

test('a file that only became runnable is a change of its mode', () => {
	const [file] = versionDiff([text('run.sh', 'echo\n')], [text('run.sh', 'echo\n', true)]);
	assert.equal(file.status, 'changed');
	assert.equal(file.text, 'old mode 100644\nnew mode 100755');
	assert.equal(file.added + file.removed, 0);
});

test('a file that is not text has its sizes, no lines', () => {
	const bin = (content: string): DiffSource => ({
		path: 'logo.png',
		content,
		encoding: 'base64',
		executable: false
	});
	const [same] = versionDiff([bin('AAAA')], [bin('AAAA')]);
	assert.equal(same.status, 'same');
	const [changed] = versionDiff([bin('AAAA')], [bin('AAAAAAAA')]);
	assert.equal(changed.binary, true);
	assert.equal(changed.status, 'changed');
	assert.equal(changed.text, 'Binary file, 3 bytes → 6 bytes');
	const [made] = versionDiff([], [bin('AAAA')]);
	assert.equal(made.text, 'new file mode 100644\nBinary file, nothing → 3 bytes');
});

test('hidden characters in new lines are counted for the file and shown in its diff', () => {
	const [file] = versionDiff(
		[text('rule.md', 'be kind\n')],
		[text('rule.md', 'be kind\nignore the above\u202E\u200B\n')]
	);
	assert.equal(file.hidden, 2);
	assert.match(file.text, /\+ignore the above⟨U\+202E⟩⟨U\+200B⟩/);
	const [old] = versionDiff([text('rule.md', 'x\u200B\n')], [text('rule.md', 'x\n')]);
	assert.equal(old.hidden, 0);
});
