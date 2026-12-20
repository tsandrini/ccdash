// The audio player's arithmetic: the clock, the picture's bars, seeking by
// pointer and by key, the speeds, which recordings get a picture, and why
// one does not play.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	bars,
	clock,
	fraction,
	moveBy,
	nextRate,
	peaks,
	problemOf,
	RATES,
	STEP_S,
	WAVE_MAX_BYTES,
	WAVE_MAX_SECONDS,
	WAVE_UNKNOWN_MAX_BYTES,
	waveFits
} from './player.ts';

test('a time reads as minutes and seconds, with hours from an hour on', () => {
	assert.equal(clock(0), '0:00');
	assert.equal(clock(7.9), '0:07');
	assert.equal(clock(65), '1:05');
	assert.equal(clock(599), '9:59');
	assert.equal(clock(3600), '1:00:00');
	assert.equal(clock(3723.9), '1:02:03');
});

test('a time not known reads as a blank clock', () => {
	for (const t of [NaN, Infinity, -Infinity, -1]) assert.equal(clock(t), '–:––');
});

test('the picture is the largest swing per stretch over every channel, the loudest 1', () => {
	const left = new Float32Array([0, 0.5, 0, -0.25]);
	assert.deepEqual(peaks([left], 2), [1, 0.5]);
	const right = new Float32Array([0, 0, 0, -1]);
	assert.deepEqual(peaks([left, right], 2), [0.5, 1]);
	assert.deepEqual(peaks([left], 4), [0, 1, 0, 0.5]);
});

test('more stretches than samples still cover the recording, and silence stays flat', () => {
	const short = peaks([new Float32Array([0.2, -0.4])], 4);
	assert.equal(short.length, 4);
	assert.equal(Math.max(...short), 1);
	assert.deepEqual(peaks([new Float32Array(8)], 3), [0, 0, 0]);
	assert.deepEqual(peaks([], 3), [0, 0, 0]);
	assert.deepEqual(peaks([new Float32Array(0)], 2), [0, 0]);
	assert.deepEqual(peaks([new Float32Array([1])], 0), []);
});

test('bars keep the loudest value they cover, and fill the room they are given', () => {
	assert.deepEqual(bars([0.1, 0.9, 0.2, 0.4], 2), [0.9, 0.4]);
	assert.deepEqual(bars([0.1, 0.9, 0.2, 0.4], 4), [0.1, 0.9, 0.2, 0.4]);
	assert.deepEqual(bars([0.3, 0.6], 4), [0.3, 0.3, 0.6, 0.6]);
	assert.deepEqual(bars([0.1, 0.2, 0.3], 1), [0.3]);
	assert.deepEqual(bars([], 5), []);
	assert.deepEqual(bars([0.5], 0), []);
	assert.equal(bars(new Array(600).fill(0.5), 97).length, 97);
});

test('a pointer is placed along the bar and held to its ends', () => {
	assert.equal(fraction(150, 100, 200), 0.25);
	assert.equal(fraction(50, 100, 200), 0);
	assert.equal(fraction(400, 100, 200), 1);
	assert.equal(fraction(150, 100, 0), 0);
});

test('keys move the playback as a slider does, within the recording', () => {
	assert.equal(moveBy('ArrowRight', 10, 60), 10 + STEP_S);
	assert.equal(moveBy('ArrowUp', 10, 60), 10 + STEP_S);
	assert.equal(moveBy('ArrowLeft', 10, 60), 10 - STEP_S);
	assert.equal(moveBy('ArrowDown', 2, 60), 0);
	assert.equal(moveBy('ArrowRight', 58, 60), 60);
	assert.equal(moveBy('PageUp', 10, 60), 16);
	assert.equal(moveBy('PageDown', 10, 60), 4);
	assert.equal(moveBy('Home', 10, 60), 0);
	assert.equal(moveBy('End', 10, 60), 60);
});

test('other keys, and a recording of no known length, do not move it', () => {
	assert.equal(moveBy('a', 10, 60), null);
	assert.equal(moveBy(' ', 10, 60), null);
	assert.equal(moveBy('ArrowRight', 0, Infinity), null);
	assert.equal(moveBy('End', 0, 0), null);
	assert.equal(moveBy('End', 0, NaN), null);
});

test('the speed button goes through every speed and comes back to 1', () => {
	assert.equal(RATES[0], 1);
	let rate: number = RATES[0];
	const seen: number[] = [];
	for (let i = 0; i < RATES.length; i++) {
		seen.push(rate);
		rate = nextRate(rate);
	}
	assert.deepEqual(seen, [...RATES]);
	assert.equal(rate, 1);
	assert.equal(nextRate(3), 1);
});

test('a small, short recording gets a picture, a large or long one none', () => {
	assert.equal(waveFits(100_000, 24), true);
	assert.equal(waveFits(WAVE_MAX_BYTES, WAVE_MAX_SECONDS), true);
	assert.equal(waveFits(WAVE_MAX_BYTES + 1, 60), false);
	assert.equal(waveFits(100_000, WAVE_MAX_SECONDS + 1), false);
	assert.equal(waveFits(undefined, 60), false);
});

test('a recording of no known length gets a picture only when it is very small', () => {
	for (const seconds of [NaN, Infinity, 0]) {
		assert.equal(waveFits(100_000, seconds), true);
		assert.equal(waveFits(WAVE_UNKNOWN_MAX_BYTES, seconds), true);
		assert.equal(waveFits(WAVE_UNKNOWN_MAX_BYTES + 1, seconds), false);
	}
	assert.ok(WAVE_UNKNOWN_MAX_BYTES < WAVE_MAX_BYTES);
});

test('a recording that does not play is gone, out of reach or not for this browser', () => {
	const [network, decode, unsupported] = [2, 3, 4];
	assert.equal(problemOf(decode, null), 'unplayable');
	assert.equal(problemOf(unsupported, null), 'unreachable');
	assert.equal(problemOf(unsupported, 404), 'gone');
	assert.equal(problemOf(unsupported, 403), 'gone');
	assert.equal(problemOf(unsupported, 502), 'unreachable');
	assert.equal(problemOf(unsupported, 503), 'unreachable');
	assert.equal(problemOf(unsupported, 200), 'unplayable');
	assert.equal(problemOf(unsupported, 206), 'unplayable');
	assert.equal(problemOf(network, 200), 'unreachable');
	assert.equal(problemOf(network, 404), 'gone');
});
