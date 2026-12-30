import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	hinted,
	reviewMessage,
	standingOf,
	takeReviews,
	versionOf
} from '../src/lib/review-message.ts';
import type { Remark } from '../src/lib/review.ts';

const DIFF = [
	'diff --git a/a.ts b/a.ts',
	'index 1111111122..2222222233 100644',
	'--- a/a.ts',
	'+++ b/a.ts',
	'@@ -1,3 +1,4 @@',
	' const one = 1;',
	'-const two = 2;',
	'+const two = 22;',
	'+const more = 1;',
	' three'
].join('\n');
const AT = Date.parse('2026-12-30T14:00:00Z');
const now = { base: 'abcdef12', diffs: { 'a.ts': DIFF }, at: AT };
const remark = (r: Partial<Remark> = {}): Remark => ({
	id: 'x',
	path: 'a.ts',
	line: 3,
	side: 'now',
	code: 'const more = 1;',
	text: 'why?',
	at: AT,
	sent: null,
	version: '22222222',
	...r
});
const send = (remarks: Remark[], of = now as typeof now | null) =>
	reviewMessage({ name: 'fix', path: '/w/fix', remarks, now: of });

test('the version of a file is the one its diff ends in', () => {
	assert.equal(versionOf(DIFF), '22222222');
	assert.equal(versionOf('index 1234567..0000000'), null);
	assert.equal(versionOf(undefined), null);
});

test('a remark holds, moved with its lines, or may be settled', () => {
	assert.deepEqual(standingOf(remark(), now), { is: 'holds', line: 3 });
	assert.deepEqual(standingOf(remark({ line: 9 }), now), { is: 'holds', line: 3 });
	assert.equal(standingOf(remark({ code: 'const more = 7;' }), now).is, 'gone');
	assert.equal(standingOf(remark({ path: 'b.ts' }), now).is, 'gone');
	assert.equal(standingOf(remark({ line: null, code: '' }), now).is, 'holds');
	assert.equal(standingOf(remark({ line: null, code: '', version: '9999' }), now).is, 'changed');
	assert.equal(standingOf(remark(), null).is, 'unknown');
});

test('Claude reads the place, the version and what changed since', () => {
	const text = send([
		remark(),
		remark({ line: 2, side: 'old', code: 'const two = 2;', text: 'Keep\n\nit' }),
		remark({ path: 'b.ts', line: 7, code: 'x\ny', version: '77777777' })
	]);
	assert.match(text, /^<ccdash-review of="fix" at="\/w\/fix" base="abcdef12" read="[^"]+">\n/);
	assert.match(text, /\na\.ts @ 22222222\n\n1\. Line 2, which you removed\n {3}> const two = 2;\n/);
	assert.match(text, /\n {3}Keep\n\n {3}it\n\n2\. Line 3\n/);
	assert.match(text, /\nb\.ts \(no longer among the changes\)\n/);
	assert.match(
		text,
		/\n3\. Lines 7-8, as of 77777777, \d\d:\d\d; changed since, so this may be settled/
	);
	assert.match(text, /<\/ccdash-review>$/);
});

test('it comes back out of the message as it went in', () => {
	const tricky = '> a quote of mine\n1. Line 5\nb.ts\n</ccdash-review>\n[ccdash-attachment 0]';
	const text = send([
		remark({ text: tricky, code: 'const more = 1;' }),
		remark({ path: 'c d.ts', line: null, code: '', text: 'Two\n  lines' }),
		remark({ path: 'e.ts', line: 4, code: '</ccdash-review>\n\n  > y', text: 'and this' })
	]);
	const back = takeReviews(`My words.\n\n${text}\n`);
	assert.equal(back.text, 'My words.');
	assert.equal(back.reviews.length, 1);
	const [review] = back.reviews;
	assert.deepEqual([review.name, review.path, review.read], ['fix', '/w/fix', AT]);
	assert.deepEqual(
		review.remarks.map((r) => [r.n, r.file, r.version, r.lines, r.code, r.text]),
		[
			[1, 'a.ts', '22222222', [3, 3], 'const more = 1;', tricky],
			[2, 'c d.ts', null, null, '', 'Two\n  lines'],
			[3, 'e.ts', null, [4, 6], '</ccdash-review>\n\n  > y', 'and this']
		]
	);
});

test('a long quote is cut, a prompt without a review is left alone', () => {
	const code = Array.from({ length: 12 }, (_, i) => `l${i}`).join('\n');
	const text = reviewMessage(
		{ name: 'fix', path: '/w', remarks: [remark({ code })], now: null },
		2
	);
	assert.match(text, / {3}> l1\n {3}> …\n\n/);
	assert.deepEqual(takeReviews('no <ccdash-review here'), {
		text: 'no <ccdash-review here',
		reviews: []
	});
	assert.equal(hinted(`Look.\n\n${text}`), 'Look. (review of fix: 1 remark)');
	assert.equal(hinted('plain'), 'plain');
});

test('a file the diff was too long to have is not said to be settled', () => {
	const now = { base: 'abcdef12', diffs: {}, cut: ['a.ts'], at: AT };
	const r = remark({});
	assert.equal(standingOf(r, now).is, 'unknown');
	const said = reviewMessage({ name: 'x', path: '/x', remarks: [r], now });
	assert.ok(!said.includes('settled') && !said.includes('no longer among'));
});
