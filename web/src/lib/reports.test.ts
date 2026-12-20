// Reports: the periods of the When filter, where a report belongs, the
// passage of an abstract a search found, and a filter's counted choices.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	choices,
	localDay,
	madeAt,
	periodOf,
	projectKey,
	publishedAt,
	readable,
	whereOf
} from './reports.ts';

const at = (y: number, m: number, d: number, h = 12) => new Date(y, m - 1, d, h).getTime();

test('a period goes by calendar days, not by hours since', () => {
	const now = at(2026, 12, 20, 0) + 30 * 60_000;
	assert.equal(periodOf(at(2026, 12, 20, 0), now), 'today');
	// NOTE: an hour before, yet the day before
	assert.equal(periodOf(at(2026, 12, 19, 23), now), 'week');
	assert.equal(periodOf(at(2026, 12, 14), now), 'week');
	assert.equal(periodOf(at(2026, 12, 13), now), 'month');
	assert.equal(periodOf(at(2026, 11, 21), now), 'month');
	assert.equal(periodOf(at(2026, 11, 20), now), 'earlier');
	assert.equal(periodOf(at(2025, 1, 1), now), 'earlier');
});

test('a moment after now (another clock) is today', () => {
	const now = at(2026, 12, 20);
	assert.equal(periodOf(now + 60_000, now), 'today');
});

test('where a report belongs names the workspace only when asked', () => {
	const inProject = { workspace: 'acme', project: 'shop' };
	const wide = { workspace: 'acme', project: null };
	assert.equal(whereOf(inProject, true), 'acme / shop');
	assert.equal(whereOf(inProject, false), 'shop');
	assert.equal(whereOf(wide, true), 'acme');
	assert.equal(whereOf(wide, false), '');
	assert.equal(projectKey(inProject), 'acme/shop');
	assert.equal(projectKey(wide), 'acme/');
});

test('an abstract reads as text: no links, emphasis, ticks or list marks', () => {
	assert.equal(
		readable(
			'**The archive is 8-bit.** `force_8bit: true` in\n\n- [[fleet-store]]\n## Next\n1. done'
		),
		'The archive is 8-bit. force_8bit: true in fleet-store Next done'
	);
	assert.equal(readable('a [single] bracket stays'), 'a [single] bracket stays');
	assert.equal(readable('  \n '), '');
});

test('choices count the rows, keep what is picked, and follow the order given', () => {
	const rows = ['b', 'a', 'b', 'c'];
	const label = (v: string) => v.toUpperCase();
	assert.deepEqual(
		choices(rows, (r) => r, label, []),
		[
			{ value: 'a', label: 'A', count: 1 },
			{ value: 'b', label: 'B', count: 2 },
			{ value: 'c', label: 'C', count: 1 }
		]
	);
	assert.deepEqual(
		choices(rows, (r) => r, label, ['z'], ['c', 'z', 'b', 'a', 'q']).map((c) => [c.value, c.count]),
		[
			['c', 1],
			['z', 0],
			['b', 2],
			['a', 1]
		]
	);
});

test('a report is made when it was published, unless its publisher named another day', () => {
	const published = at(2026, 11, 5, 15);
	const plain = { date: null, published_at: published, updated_at: published + 9 };
	assert.equal(madeAt(plain), published);
	assert.equal(madeAt({ ...plain, date: localDay(published) }), published);
	assert.equal(madeAt({ ...plain, date: '2026-06-23' }), at(2026, 6, 23, 0));
	assert.equal(madeAt({ ...plain, date: '23 June' }), published);
	// NOTE: a day no calendar has is none, not a roll-over into another
	assert.equal(madeAt({ ...plain, date: '2026-13-45' }), published);
	assert.equal(madeAt({ ...plain, date: '2026-02-30' }), published);
	// a day after the publish is the publish
	assert.equal(madeAt({ ...plain, date: '2027-01-01' }), published);
	// the UTC day the hub writes for a file is the same day
	assert.equal(
		madeAt({ ...plain, date: new Date(published).toISOString().slice(0, 10) }),
		published
	);
	// NOTE: a note archived later changes `updated_at`, not when the file was published
	assert.equal(publishedAt(plain), published);
	assert.equal(publishedAt({ published_at: null, updated_at: 7 }), 7);
	assert.equal(madeAt({ date: null, published_at: null, updated_at: 7 }), 7);
});

test('a local day is the calendar day here', () => {
	assert.equal(localDay(at(2026, 1, 2, 0)), '2026-01-02');
	assert.equal(localDay(at(2026, 12, 31, 23)), '2026-12-31');
});
