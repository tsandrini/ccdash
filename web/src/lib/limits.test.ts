import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { LimitHistory, LimitWindow, Spent } from './api/types.ts';

type Heatmap = Spent['heatmap'];
import {
	PEAK_BINS,
	band,
	binPeaks,
	counts,
	daily,
	pace,
	perBucket,
	spread,
	steadiness,
	summary,
	valueAt
} from './limits.ts';

const H = 3_600_000;
const D = 24 * H;
const W = 7 * D;

/** A week from `start` that climbs evenly to `peak` over its first `days`. */
function week(start: number, peak: number, opts: Partial<LimitWindow> = {}, days = 6): LimitWindow {
	const curve: [number, number][] = [[0, 0]];
	for (let d = 1; d <= days; d++) curve.push([d * D, (peak * d) / days]);
	return {
		start,
		end: start + W,
		last: start + days * D,
		peak,
		full_at: peak >= 100 ? start + days * D : null,
		open: false,
		from_start: true,
		curve,
		...opts
	};
}

const history = (windows: LimitWindow[], days: [number, number][] = []): LimitHistory => ({
	key: 'seven_day',
	window_ms: W,
	windows,
	spent: { days, heatmap: Array.from({ length: 7 }, () => Array(24).fill(0)) as Heatmap }
});

test('a spread has the median, the middle half and the sample deviation', () => {
	assert.equal(spread([]), null);
	const s = spread([4, 1, 3, 2])!;
	assert.deepEqual([s.n, s.median, s.q1, s.q3, s.min, s.max], [4, 2.5, 1.75, 3.25, 1, 4]);
	assert.equal(s.mean, 2.5);
	assert.equal(s.p90.toFixed(1), '3.7');
	assert.equal(s.sd.toFixed(4), '1.2910');
	assert.equal(spread([7])!.sd, 0);
});

test('a summary counts the weeks at the limit and leaves the short ones out', () => {
	const now = 10 * W + 3 * D;
	const h = history([
		week(6 * W, 60),
		week(7 * W, 100),
		// cut short by a reset ahead of time, at 100 % for a day before it
		{ ...week(8 * W, 100, {}, 2), end: 8 * W + 3 * D },
		week(8 * W + 3 * D, 92, { end: 9 * W }),
		week(9 * W, 40),
		week(10 * W, 30, { open: true, last: now })
	]);
	const s = summary(h, now);
	assert.equal(s.windows.length, 5);
	assert.equal(s.closed.length, 4);
	assert.equal(s.short, 1);
	assert.equal(s.full.length, 2);
	assert.equal(s.near, 1);
	assert.equal(s.lockedMs, D + D, 'a day each');
	assert.deepEqual(
		[s.left!.median, s.left!.min, s.left!.max],
		[(40 + 8) / 2, 0, 60],
		'what the closed weeks left: 40, 0, 8, 60'
	);
	assert.ok(counts(h.windows[5], W), 'the open week counts');
});

test('the days spread from the first one that spent anything, whole days only', () => {
	const days: [number, number][] = [
		[0, 0],
		[D, 10],
		[2 * D, 0],
		[3 * D, 30],
		[4 * D, 20],
		[5 * D, 2]
	];
	const d = daily(history([], days), 0, 5 * D + 6 * H)!;
	assert.equal(d.days.length, 5, 'the chart has the partial day');
	assert.equal(d.whole, 4);
	assert.equal(d.idle, 1);
	assert.equal(d.active!.median, 20);
	assert.deepEqual(d.busiest, [3 * D, 30]);
	assert.equal(d.variation, 0.5);
	assert.equal(steadiness(d.variation!), 'Uneven');
	assert.equal(steadiness(0.2), 'Steady');
	assert.equal(steadiness(1.4), 'Spiky');
	assert.equal(daily(history([], [[0, 0.2]]), 0, D), null, 'nothing worth a day');
	const short = daily(history([], [[0, 5]]), 18 * H, D)!;
	assert.deepEqual([short.whole, short.active, short.busiest], [0, null, null], 'a range of hours');
});

test('this week stands against the weeks before at the same point', () => {
	const now = 10 * W + 3 * D;
	const h = history([
		week(7 * W, 60),
		week(8 * W, 90),
		week(9 * W, 30),
		{ ...week(10 * W, 50, { open: true, last: now }), peak: 50 }
	]);
	assert.equal(valueAt(h.windows[0], 3 * D), 30);
	assert.equal(valueAt(h.windows[0], 3 * D - 1), 20, 'the last point before');
	assert.equal(valueAt(h.windows[0], 6.5 * D), 60, 'after its last reading it stays');
	const p = pace(h, now, 52)!;
	assert.equal(p.elapsed, 3 * D);
	assert.equal(p.used, 52);
	assert.deepEqual([p.usual.min, p.usual.median, p.usual.max], [15, 30, 45]);
	// what each spent from here: 30, 45, 15
	assert.deepEqual([p.ends.min, p.ends.median, p.ends.max], [67, 82, 97]);
	assert.equal(pace(history(h.windows.slice(2)), now), null, 'one week to compare is too few');
	const late = { ...h.windows[2], from_start: false, curve: h.windows[2].curve.slice(4) };
	assert.deepEqual(
		pace(history([h.windows[0], h.windows[1], late, h.windows[3]]), now, 52)!.usual.median,
		37.5,
		'a week read from its middle on is left out'
	);
});

test('the band is the median and middle half of the climbs', () => {
	const b = band([week(0, 60), week(W, 30), week(2 * W, 90)], W, D);
	assert.equal(b.length, 8);
	assert.deepEqual(b[3], { at: 3 * D, q1: 22.5, median: 30, q3: 37.5 });
	assert.deepEqual(band([week(0, 60)], W), [], 'nothing to make a band of');
});

test('peaks fall into their bins and days into their buckets', () => {
	const peaks = [10, 25, 80, 95, 99.5, 100].map((peak) => week(0, peak));
	assert.deepEqual(binPeaks(peaks), [1, 1, 0, 1, 1, 2]);
	assert.equal(PEAK_BINS.length, 6);
	assert.deepEqual(
		perBucket(
			[
				[0, 1],
				[D, 2],
				[8 * D, 4]
			],
			[0, W],
			W
		),
		[3, 4]
	);
});
