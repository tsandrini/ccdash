import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	boxOf,
	edgeAt,
	fitsBeside,
	oneAtATime,
	PANE,
	placesOf,
	RAIL,
	rectOf,
	shapeOf,
	stretched,
	USUAL
} from './places.ts';

const room = (width: number, pane: number) => width / 16 - RAIL - pane;

test('a vertical monitor and a tablet held upright are one shape, a desktop another', () => {
	assert.deepEqual(
		[
			[1080, 1920],
			[864, 1536],
			[820, 1180]
		].map(([w, h]) => shapeOf(w, h)),
		['upright', 'upright', 'upright']
	);
	assert.deepEqual([shapeOf(1440, 900), shapeOf(1180, 820)], ['wide', 'small']);
});

test('an upright window has the sessions beside the page and the dock when asked for', () => {
	assert.deepEqual([USUAL.upright.pane, USUAL.upright.dock], ['stays', 'over']);
});

test('where only the chat fits it is the phone layout', () => {
	const one = [
		[390, 844, 16],
		[844, 390, 16],
		[820, 1180, 20],
		[700, 1000, 16]
	];
	const more = [
		[820, 1180, 16],
		[768, 1024, 16],
		[864, 1536, 16],
		[1280, 460, 16]
	];
	assert.deepEqual(
		one.map(([w, h, rem]) => oneAtATime(w, h, rem)),
		one.map(() => true)
	);
	assert.deepEqual(
		more.map(([w, h, rem]) => oneAtATime(w, h, rem)),
		more.map(() => false)
	);
});

test('the dock fits beside the chat where both keep a width that is of use', () => {
	assert.ok(fitsBeside(room(1080, PANE.upright)));
	assert.ok(!fitsBeside(room(864, PANE.upright)));
	assert.ok(fitsBeside(room(864, 0)), 'with the sessions put away');
	assert.ok(fitsBeside(room(1280, PANE.wide)));
});

test('junk that was kept is as good as nothing, part by part', () => {
	assert.deepEqual(placesOf(null, USUAL.wide), USUAL.wide);
	assert.deepEqual(placesOf({ pane: 'over', dock: 'left', box: { x: 'a' } }, USUAL.upright), {
		...USUAL.upright,
		pane: 'over'
	});
	assert.equal(placesOf({ box: { x: 3, y: 0, w: 20, h: 20 } }, USUAL.wide).box.x, 1);
});

const free = { left: 10, top: 10, width: 800, height: 600 };

test('a floating dock keeps to its corner when the window grows', () => {
	const box = boxOf({ left: 410, top: 10, width: 400, height: 300 }, free, 16);
	assert.deepEqual([box.x, box.y], [1, 0]);
	const wider = { ...free, width: 1200 };
	assert.equal(rectOf(box, wider, 16).left, 810);
});

test('it never leaves the page, nor is larger than it', () => {
	const far = boxOf({ left: 5000, top: -300, width: 400, height: 300 }, free, 16);
	assert.deepEqual(rectOf(far, free, 16), { left: 410, top: 10, width: 400, height: 300 });
	const large = rectOf({ x: 1, y: 1, w: 200, h: 200 }, free, 16);
	assert.deepEqual(large, free);
});

test('an edge moves alone, and stops at the least size and at the page', () => {
	const rect = { left: 200, top: 100, width: 400, height: 300 };
	assert.deepEqual(stretched(rect, 'w', -50, 9, free, 16), { ...rect, left: 150, width: 450 });
	assert.equal(stretched(rect, 'e', -1000, 0, free, 16).width, 256);
	assert.equal(stretched(rect, 'se', 1000, 1000, free, 16).height, 510);
});

test('near an edge of the page it goes there, else it floats', () => {
	const page = { width: 1000, height: 800 };
	assert.equal(edgeAt(980, 300, page, 16), 'right');
	assert.equal(edgeAt(500, 790, page, 16), 'bottom');
	assert.equal(edgeAt(990, 770, page, 16), 'right');
	assert.equal(edgeAt(500, 300, page, 16), null);
});
