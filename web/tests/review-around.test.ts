import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ALL, around, gapsOf, mayGoOn, nowOf, restOf } from '../src/lib/review-around.ts';
import { standingOf } from '../src/lib/review-message.ts';
import { hunksOf, type Remark, type Row } from '../src/lib/review.ts';

/** A file of 60 lines: the 10th went, two came after the 40th. */
const whole = (() => {
	const lines: string[] = [];
	for (let i = 1; i <= 60; i++) {
		lines.push(i === 10 ? `-line ${i}` : ` line ${i}`);
		if (i === 40) lines.push('+new a', '+new b');
	}
	return hunksOf(['@@ -1,60 +1,61 @@', ...lines].join('\n'))[0].rows;
})();
const git = [
	'@@ -7,7 +7,6 @@ fn first()',
	' line 7',
	' line 8',
	' line 9',
	'-line 10',
	' line 11',
	' line 12',
	' line 13',
	'@@ -38,6 +37,8 @@ fn second()',
	' line 38',
	' line 39',
	' line 40',
	'+new a',
	'+new b',
	' line 41',
	' line 42',
	' line 43'
].join('\n');
const olds = (rows: Row[]) => [rows[0].old, rows.at(-1)!.old];

test('with nothing asked for, the parts are the ones git makes', () => {
	const { hunks, rest } = around(whole, [], hunksOf(git));
	assert.deepEqual(hunks, hunksOf(git));
	assert.equal(rest, 17);
	assert.deepEqual(gapsOf(hunks), [
		[1, 6],
		[14, 37]
	]);
	assert.deepEqual(restOf(hunks), [44, Infinity]);
});

test('more lines come after a part, before one, and close the gap', () => {
	const down = around(whole, [[14, 20]], hunksOf(git)).hunks;
	assert.deepEqual(olds(down[0].rows), [7, 20]);
	assert.deepEqual([down[1].skipped, down[1].about], [17, 'fn second()']);
	const up = around(whole, [[30, 37]], hunksOf(git)).hunks;
	assert.deepEqual(olds(up[1].rows), [30, 43]);
	assert.equal(up[1].about, '', 'it begins elsewhere: what git said of it is not so any more');
	assert.equal(around(whole, [[14, 37]], hunksOf(git)).hunks.length, 1);
});

test('the whole file is one part with nothing left out', () => {
	const { hunks, rest } = around(whole, [ALL], hunksOf(git));
	assert.equal(hunks.length, 1);
	assert.equal(hunks[0].rows.length, whole.length);
	assert.deepEqual([rest, gapsOf(hunks)], [0, [null]]);
});

test('git stops three lines after a change, or where the file ends', () => {
	assert.ok(mayGoOn(hunksOf(git)));
	assert.ok(!mayGoOn(hunksOf('@@ -1,2 +1,2 @@\n-a\n+b\n c')));
	assert.ok(!mayGoOn([]));
});

test('a line nothing changed is found by what moved it', () => {
	const rows = hunksOf(git).flatMap((h) => h.rows);
	assert.deepEqual(
		[5, 20, 50].map((n) => nowOf(n, rows)),
		[5, 19, 51]
	);
});

test('a remark on a line around the changes holds until that line changes', () => {
	const remark: Remark = {
		id: 'a',
		path: 'f',
		line: 19,
		old: 20,
		side: 'now',
		code: 'line 20\nline 21',
		text: '?',
		at: 0,
		sent: null
	};
	const now = (diff: string) => ({ base: '', at: 0, diffs: { f: diff } });
	assert.deepEqual(standingOf(remark, now(git)), { is: 'holds', line: 19 });
	assert.deepEqual(standingOf(remark, now('')), { is: 'holds', line: 20 });
	const hit =
		'@@ -18,6 +18,6 @@\n line 18\n line 19\n line 20\n-line 21\n+other\n line 22\n line 23';
	assert.equal(standingOf(remark, now(hit)).is, 'gone');
	const between =
		'@@ -18,6 +18,7 @@\n line 18\n line 19\n line 20\n+x\n line 21\n line 22\n line 23';
	assert.equal(standingOf(remark, now(between)).is, 'gone');
});
