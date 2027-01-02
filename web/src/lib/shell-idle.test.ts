import assert from 'node:assert/strict';
import { test } from 'node:test';
import { endsAt, inUnit, parseTime, timeoutWords } from './shell-idle.ts';

const HOUR = 3_600_000;
const idle = { is: 'idle', since: 10 * HOUR } as const;

test('an idle shell ends after its own time, else after the shared one', () => {
	assert.equal(endsAt({ doing: idle, timeout_mins: null }, 24), 34 * HOUR);
	assert.equal(endsAt({ doing: idle, timeout_mins: 30 }, 24), 10.5 * HOUR);
	assert.equal(endsAt({ doing: idle, timeout_mins: 30 }, 0), 10.5 * HOUR);
});

test('a shell that is busy, kept for good or not known about has no end', () => {
	assert.equal(endsAt({ doing: { is: 'running', command: 'cargo' }, timeout_mins: 30 }, 24), null);
	assert.equal(endsAt({ doing: { is: 'unknown' }, timeout_mins: 30 }, 24), null);
	assert.equal(endsAt({ doing: idle, timeout_mins: 0 }, 24), null);
	assert.equal(endsAt({ doing: idle, timeout_mins: null }, 0), null);
});

test('a time is said in the largest unit that fits it', () => {
	assert.deepEqual(inUnit(1440), { n: 1, unit: 'days' });
	assert.deepEqual(inUnit(36 * 60), { n: 36, unit: 'hours' });
	assert.deepEqual(inUnit(90), { n: 90, unit: 'minutes' });
	assert.equal(timeoutWords(0), 'never');
	assert.equal(timeoutWords(60), '1 hour');
	assert.equal(timeoutWords(3 * 1440), '3 days');
});

test('a typed time is a number and the start of a unit', () => {
	for (const [text, mins] of [
		['45m', 45],
		['45 min', 45],
		['30 mins', 30],
		['3h', 180],
		['2 hrs', 120],
		['1.5 hours', 90],
		['1,5h', 90],
		['2d', 2880],
		['1 Day', 1440],
		['1w', 10080],
		['12', 720]
	] as const)
		assert.equal(parseTime(text), mins, text);
});

test('only a whole time within a year is taken', () => {
	for (const text of ['', 'never', 'h', '0h', '-1d', '0.001h', '366 days', '3 moons', '1h 30m'])
		assert.equal(parseTime(text), null, text);
});
