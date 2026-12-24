// Ranges of time: resolved on the device's clock as the hub resolves them,
// moved, doubled, named, and their form in an address and a request.
// NOTE: a zone with a change of the clocks, whatever the machine's: 25 October 2026 has 25 hours
process.env.TZ = 'Europe/Prague';

import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	PRESETS,
	fromInputValue,
	rangeLabel,
	rangeOf,
	rangeProblem,
	rangeQuery,
	rangeText,
	resolveExpression,
	resolveRange,
	sameRange,
	shiftRange,
	toInputValue,
	zoomOut,
	type TimeRange
} from './time-range.ts';

const MIN = 60_000;
const at = (y: number, m: number, d: number, h = 0, min = 0) =>
	new Date(y, m - 1, d, h, min).getTime();
// Wednesday, two in the afternoon
const NOW = at(2026, 10, 21, 14);
const last30: TimeRange = { kind: 'relative', minutes: 30 };
const fixed: TimeRange = { kind: 'absolute', from: NOW - 120 * MIN, to: NOW - 60 * MIN };
const today: TimeRange = { kind: 'expression', from: 'now/d', to: 'now' };

test('a bound is taken from now, then to the start of its unit', () => {
	for (const [text, moment] of [
		['now', NOW],
		['now-15m', NOW - 15 * MIN],
		['now-2h', NOW - 120 * MIN],
		['now-1w', at(2026, 10, 14, 14)],
		['now-1M', at(2026, 9, 21, 14)],
		['now/h', NOW],
		['now/d', at(2026, 10, 21)],
		['now/w', at(2026, 10, 19)],
		['now/M', at(2026, 10, 1)],
		['now/y', at(2026, 1, 1)],
		['now-1d/d', at(2026, 10, 20)],
		['now-1M/M', at(2026, 9, 1)]
	] as const)
		assert.equal(resolveExpression(text, NOW), moment, text);
});

test('a day back keeps the clock across its change, 24 hours do not', () => {
	const monday = at(2026, 10, 26, 0, 30);
	assert.equal(resolveExpression('now-1d', monday), at(2026, 10, 25, 0, 30));
	assert.equal(resolveExpression('now-24h', monday), at(2026, 10, 25, 1, 30));
	assert.equal(resolveExpression('now-1d/d', monday), at(2026, 10, 25));
});

test('a month back ends with the shorter month', () => {
	assert.equal(resolveExpression('now-1M', at(2026, 3, 31, 8)), at(2026, 2, 28, 8));
	assert.equal(resolveExpression('now-1y', at(2028, 2, 29)), at(2027, 2, 28));
});

test('what is not in the grammar is no bound', () => {
	for (const text of ['now+5m', 'yesterday', 'now-5mo', 'now-', 'now/x', ''])
		assert.equal(resolveExpression(text, NOW), null, text);
});

test('the arrows move a range by its length, forward only up to now', () => {
	const moved = shiftRange(last30, -1, NOW);
	assert.deepEqual(moved, { kind: 'absolute', from: NOW - 60 * MIN, to: NOW - 30 * MIN });
	assert.deepEqual(shiftRange(fixed, 1, NOW), {
		kind: 'absolute',
		from: NOW - 60 * MIN,
		to: NOW
	});
	assert.equal(shiftRange(last30, 1, NOW), null);
	assert.equal(shiftRange(today, 1, NOW), null);
});

test('twice as long is around the same middle, up to now', () => {
	assert.deepEqual(zoomOut(fixed, NOW), {
		kind: 'absolute',
		from: NOW - 150 * MIN,
		to: NOW - 30 * MIN
	});
	assert.deepEqual(resolveRange(zoomOut(last30, NOW), NOW), { from: NOW - 60 * MIN, to: NOW });
});

test("the inputs speak the device's clock, and no day the calendar lacks", () => {
	assert.equal(toInputValue(NOW), '2026-10-21T14:00');
	assert.equal(fromInputValue('2026-10-21T14:00'), NOW);
	assert.equal(fromInputValue('2026-10-21 14:00:07'), NOW + 7000);
	for (const none of ['', 'yesterday', '2026-02-31T10:00', '2026-10-21'])
		assert.equal(fromInputValue(none), null, none);
	assert.equal(rangeProblem(null, NOW, NOW), 'incomplete');
	assert.equal(rangeProblem(NOW, NOW, NOW), 'backwards');
	assert.equal(rangeProblem(NOW + MIN, NOW + 2 * MIN, NOW), 'future');
	assert.equal(rangeProblem(NOW - MIN, NOW + MIN, NOW), null);
});

test('a range is said by its name, else by its moments', () => {
	assert.equal(rangeLabel(last30, NOW), 'Last 30 minutes');
	assert.equal(rangeLabel(today, NOW), 'Today so far');
	assert.equal(rangeLabel(fixed, NOW), '2026-10-21 12:00 – 13:00');
	const long: TimeRange = { kind: 'absolute', from: at(2026, 10, 20, 9), to: NOW };
	assert.equal(rangeLabel(long, NOW), '2026-10-20 09:00 – 2026-10-21 14:00');
});

test('every quick range has its own id and is itself read back from an address', () => {
	assert.equal(new Set(PRESETS.map((p) => p.id)).size, PRESETS.length);
	for (const { id, range } of PRESETS) {
		assert.ok(sameRange(rangeOf(rangeText(range)), range), id);
		const { from, to } = resolveRange(range, NOW);
		assert.ok(from < to && to <= NOW, id);
	}
	assert.deepEqual(rangeOf(rangeText(fixed)), fixed);
	assert.equal(rangeOf(rangeText(null)), null);
});

test('an address that says no range is none', () => {
	for (const [from, to] of [
		['soon', ''],
		['now', ''],
		['now-0m', ''],
		['', 'now'],
		['2026-10-21T14:00:00Z', ''],
		['2026-10-21T14:00:00Z', '2026-10-20T14:00:00Z']
	])
		assert.equal(rangeOf({ from, to }), null, `${from} ${to}`);
});

test("a request leaves the present to the hub and midnight to the device's zone", () => {
	assert.deepEqual(rangeQuery(null), {
		datetime_from: undefined,
		datetime_to: undefined,
		tz: undefined
	});
	assert.equal(rangeQuery(last30).datetime_from, 'now-30m');
	assert.deepEqual(rangeQuery(today), {
		datetime_from: 'now/d',
		datetime_to: undefined,
		tz: 'Europe/Prague'
	});
	assert.equal(rangeQuery(fixed).datetime_to, new Date(NOW - 60 * MIN).toISOString());
});
