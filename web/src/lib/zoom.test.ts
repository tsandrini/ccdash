// Zooming into a picture: what stays under the finger, how far in it
// goes, that it never leaves its frame, the wheel's steps, a double tap.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { closer, FIT, held, isDouble, largest, pinch, wheelBy, zoomAt, type View } from './zoom.ts';

/** The place in the fitted picture that lies under a point of the frame. */
const under = (view: View, x: number, y: number) => [
	(x - view.x) / view.scale,
	(y - view.y) / view.scale
];
const near = (a: number[], b: number[]) =>
	a.forEach((n, i) => assert.ok(Math.abs(n - b[i]) < 1e-9, `${a} is not ${b}`));

const PHONE = { width: 400, height: 700 };
const WIDE = { width: 400, height: 225 };

test('what is under the point stays under it, zooming in and out', () => {
	const at = { x: 120, y: -40 };
	const closer = zoomAt(FIT, 3, at, 8);
	assert.equal(closer.scale, 3);
	near(under(closer, 120, -40), [120, -40]);
	near(under(zoomAt(closer, 2, { x: 10, y: 20 }, 8), 10, 20), under(closer, 10, 20));
});

test('the scale stops at the whole picture and at the largest, and the picture then stays put', () => {
	assert.deepEqual(zoomAt(FIT, 0.5, { x: 90, y: 90 }, 8), FIT);
	const most = zoomAt(FIT, 8, { x: 50, y: 0 }, 8);
	assert.deepEqual(zoomAt(most, 20, { x: -100, y: 60 }, 8), most);
});

test('two fingers: what was under their middle is under it afterwards', () => {
	const from = [
		{ x: -50, y: 0 },
		{ x: 50, y: 0 }
	] as const;
	const to = [
		{ x: -80, y: 30 },
		{ x: 120, y: 30 }
	] as const;
	const view = pinch(FIT, from, to, 8);
	assert.equal(view.scale, 2);
	near(under(view, 20, 30), [0, 0]);
});

test('two fingers moved together move the picture; on one spot they do not break it', () => {
	const from = [
		{ x: 0, y: 0 },
		{ x: 60, y: 0 }
	] as const;
	const to = [
		{ x: 10, y: 5 },
		{ x: 70, y: 5 }
	] as const;
	assert.deepEqual(pinch({ scale: 2, x: 0, y: 0 }, from, to, 8), { scale: 2, x: 10, y: 5 });
	const spot = [
		{ x: 3, y: 3 },
		{ x: 3, y: 3 }
	] as const;
	assert.deepEqual(pinch(FIT, spot, spot, 8), FIT);
});

test('no edge comes further in than the frame’s, and a side that fits stays in the middle', () => {
	assert.deepEqual(held({ scale: 2, x: 999, y: 50 }, WIDE, PHONE), { scale: 2, x: 200, y: 0 });
	assert.deepEqual(held({ scale: 4, x: -999, y: -999 }, WIDE, PHONE), {
		scale: 4,
		x: -600,
		y: -100
	});
	const whole = held({ scale: 1, x: 30, y: -30 }, WIDE, PHONE);
	assert.ok(whole.x === 0 && whole.y === 0);
});

test('a double tap goes to the picture’s own size, no less than 2 and no more than 4', () => {
	assert.equal(closer(WIDE, { width: 1200, height: 675 }), 3);
	assert.equal(closer(WIDE, WIDE), 2);
	assert.equal(closer(WIDE, { width: 8000, height: 4500 }), 4);
	assert.equal(closer({ width: 0, height: 0 }, { width: 0, height: 0 }), 2);
});

test('fingers go to twice its own size, and at least to 8', () => {
	assert.equal(largest(WIDE, WIDE), 8);
	assert.equal(largest(WIDE, { width: 8000, height: 4500 }), 40);
});

test('the wheel: away from the hand is closer, there and back is where it was, one event is no leap', () => {
	const turn = (deltaY: number, more = {}) =>
		wheelBy({ deltaY, deltaMode: 0, ctrlKey: false, ...more });
	assert.ok(turn(-100) > 1.2 && turn(-100) < 1.25);
	assert.ok(Math.abs(turn(-100) * turn(100) - 1) < 1e-9);
	assert.equal(turn(-4, { deltaMode: 1 }), turn(-100));
	assert.ok(turn(-5, { ctrlKey: true }) > turn(-5));
	assert.equal(turn(-5000), turn(-120, { ctrlKey: true }));
});

test('two taps close in time and place are a double one', () => {
	const tap = { x: 10, y: 10, at: 1000 };
	assert.equal(isDouble(null, tap), false);
	assert.equal(isDouble(tap, { x: 20, y: 5, at: 1250 }), true);
	assert.equal(isDouble(tap, { x: 10, y: 10, at: 1400 }), false);
	assert.equal(isDouble(tap, { x: 90, y: 10, at: 1100 }), false);
});
