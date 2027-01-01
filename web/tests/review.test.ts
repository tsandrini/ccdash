import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	foundIn,
	hunksOf,
	inside,
	marked,
	placeOf,
	rowKey,
	sideBySide,
	sinceThen,
	within,
	withoutBlanks,
	type Remark
} from '../src/lib/review.ts';

const DIFF = [
	'diff --git a/a.ts b/a.ts',
	'index 1..2 100644',
	'--- a/a.ts',
	'+++ b/a.ts',
	'@@ -1,3 +1,4 @@',
	' one',
	'-const two = 2;',
	'+const two = 22;',
	'+const more = 1;',
	' three',
	'@@ -20,2 +21,2 @@ function late() {',
	' a',
	'--- gone',
	'+++ came',
	'\\ No newline at end of file'
].join('\n');

const remark = (over: Partial<Remark> = {}): Remark => ({
	id: '1',
	path: 'a.ts',
	line: 3,
	side: 'now',
	code: 'const more = 1;',
	text: 'why?',
	at: 0,
	sent: null,
	...over
});

test('a diff reads as rows with their numbers on both sides', () => {
	const [first, second] = hunksOf(DIFF);
	assert.deepEqual(first.rows.map(rowKey), ['n1', 'o2', 'n2', 'n3', 'n4']);
	assert.equal(first.skipped, 0);
	assert.equal(second.about, 'function late() {');
	assert.equal(second.skipped, 16);
	// NOTE: a removed line that starts with "--" is no file header
	assert.deepEqual(
		second.rows.map((r) => [r.kind, r.text]),
		[
			['same', 'a'],
			['del', '-- gone'],
			['add', '++ came']
		]
	);
	assert.deepEqual(hunksOf(''), []);
});

test('side by side, what went stands beside what came for it', () => {
	const pairs = sideBySide(hunksOf(DIFF)[0].rows);
	assert.deepEqual(
		pairs.map((p) => [p.left?.old ?? null, p.right?.now ?? null]),
		[
			[1, 1],
			[2, 2],
			[null, 3],
			[3, 4]
		]
	);
});

test('inside a changed line only what differs is marked', () => {
	assert.deepEqual(within('const two = 2;', 'const two = 22;'), [[[12, 13]], [[12, 14]]]);
	assert.equal(within('const two = 2;', 'return await fetch(url)'), null);
	assert.equal(within('', 'x'), null);
	const rows = hunksOf(DIFF)[0].rows;
	assert.deepEqual([...inside(rows).keys()].map(rowKey), ['o2', 'n2']);
});

test('marks go into highlighted code without breaking it', () => {
	const html = '<span class="hljs-string">&quot;a&lt;b&quot;</span> + c';
	assert.equal(
		marked(html, [
			[1, 3],
			[8, 9]
		]),
		'<span class="hljs-string">&quot;<mark>a</mark><mark>&lt;</mark>b&quot;</span> + <mark>c</mark>'
	);
	assert.equal(marked(html, []), html);
	assert.equal(marked('abc', [[0, 3]]), '<mark>abc</mark>');
});

test('since you looked: only changed lines that were not there then', () => {
	const later = DIFF.replace('+const more = 1;', '+const more = 2;\n+const extra = 3;');
	const since = sinceThen(DIFF, later);
	assert.deepEqual([...since.fresh], ['n3', 'n4']);
	assert.equal(since.gone, 1);
	assert.deepEqual(sinceThen(DIFF, DIFF), { fresh: new Set(), gone: 0 });
	// a wider view of the same change is nothing new
	assert.equal(sinceThen(DIFF, DIFF.replace(' three', ' three\n four')).fresh.size, 0);
	assert.equal(sinceThen('', DIFF).fresh.size, 5);
});

test('a remark follows its line, and says when the line was changed', () => {
	const rows = hunksOf(DIFF).flatMap((h) => h.rows);
	assert.equal(placeOf(remark(), rows), 3);
	assert.equal(placeOf(remark({ line: 9 }), rows), 3);
	assert.equal(placeOf(remark({ code: 'const more = 9;' }), rows), null);
	assert.equal(placeOf(remark({ line: 2, code: 'const two = 22;\nconst more = 1;' }), rows), 3);
	assert.equal(placeOf(remark({ side: 'old', line: 2, code: 'const two = 2;' }), rows), 2);
	assert.equal(placeOf(remark({ line: null }), rows), null);
});

const patch = (...lines: string[]) => ['--- a/a', '+++ b/a', ...lines].join('\n');

test('without spaces a line that only moved in is one that stayed', () => {
	const hunks = hunksOf(
		patch(
			'@@ -1,3 +1,4 @@',
			' if (a) {',
			'-b();',
			'-old();',
			'+  b();',
			'+  fresh();',
			'+  c();',
			' }'
		)
	);
	const [h] = withoutBlanks(hunks);
	assert.deepEqual(
		h.rows.map((r) => [r.kind, r.text, r.old, r.now]),
		[
			['same', 'if (a) {', 1, 1],
			['same', '  b();', 2, 2],
			['del', 'old();', 3, null],
			['add', '  fresh();', null, 3],
			['add', '  c();', null, 4],
			['same', '}', 4, 5]
		]
	);
});

test('a part of nothing but spaces goes, and counts as skipped', () => {
	const hunks = hunksOf(
		patch('@@ -3,2 +3,2 @@', ' a', '-b', '+ b', '@@ -20,1 +20,2 @@', ' x', '+y')
	);
	const left = withoutBlanks(hunks);
	assert.equal(left.length, 1);
	assert.equal(left[0].skipped, 19);
	assert.deepEqual(withoutBlanks(hunksOf(patch('@@ -1 +1 @@', '-a b', '+a  b'))), []);
});

test('a word is found each time it is in a line, with its place', () => {
	const hunks = hunksOf(patch('@@ -1,2 +1,2 @@', ' Dock dock', '-gone', '+the docks'));
	assert.deepEqual(
		foundIn('a', hunks, 'dock').map((f) => [f.key, f.nth]),
		[
			[rowKey(hunks[0].rows[0]), 0],
			[rowKey(hunks[0].rows[0]), 1],
			[rowKey(hunks[0].rows[2]), 0]
		]
	);
	assert.deepEqual(foundIn('a', hunks, 'nowhere'), []);
});
