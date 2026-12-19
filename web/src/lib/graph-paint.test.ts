// What a canvas paints of the note graph: the backdrop is the same from one
// paint to the next, a view goes into a picture whole, the caption says
// only what it is asked to.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	BACKDROPS,
	fitted,
	paintBackdrop,
	paintCaption,
	rgba,
	type BackdropInk
} from './graph-paint.ts';

const INK: BackdropInk = { ground: [250, 250, 250], ink: [20, 20, 20], accent: [40, 90, 200] };

/** A canvas that only writes down what is asked of it. */
function sheet() {
	const calls: string[] = [];
	const fade = { addColorStop: (at: number, colour: string) => calls.push(`stop ${at} ${colour}`) };
	const ctx = new Proxy(
		{},
		{
			get: (_, name) =>
				name === 'createRadialGradient'
					? (...args: number[]) => (calls.push(`fade ${args.join(' ')}`), fade)
					: (...args: unknown[]) => void calls.push(`${String(name)} ${args.join(' ')}`),
			set: (_, name, value) => {
				calls.push(`${String(name)}= ${typeof value === 'string' ? value : 'a fade'}`);
				return true;
			}
		}
	) as unknown as CanvasRenderingContext2D;
	return { ctx, calls };
}
const painted = (kind: (typeof BACKDROPS)[number][0], strength: number, w = 300, h = 200) => {
	const { ctx, calls } = sheet();
	paintBackdrop(ctx, w, h, { kind, strength }, INK);
	return calls;
};
const count = (calls: string[], name: string) =>
	calls.filter((c) => c.startsWith(`${name} `)).length;

test('a colour for a canvas carries its opacity', () => {
	assert.equal(rgba([1, 2, 3]), 'rgba(1,2,3,1)');
	assert.equal(rgba([1, 2, 3], 0.25), 'rgba(1,2,3,0.25)');
});

test('a plain backdrop is the ground and nothing else', () => {
	assert.deepEqual(painted('plain', 1), [
		'save ',
		'fillStyle= rgba(250,250,250,1)',
		'fillRect 0 0 300 200',
		'restore '
	]);
});

test('every backdrop starts from the ground over the whole picture', () => {
	for (const [kind] of BACKDROPS) {
		const calls = painted(kind, 0.5);
		assert.deepEqual(calls.slice(0, 3), [
			'save ',
			'fillStyle= rgba(250,250,250,1)',
			'fillRect 0 0 300 200'
		]);
		assert.equal(calls.at(-1), 'restore ');
	}
});

test('the stars stay where they are from one paint to the next', () => {
	assert.deepEqual(painted('stars', 0.6), painted('stars', 0.6));
	assert.ok(count(painted('stars', 0.6), 'arc') > 5);
});

test('a stronger backdrop has more stars, and the strength ends at 1', () => {
	assert.ok(count(painted('stars', 1), 'arc') > count(painted('stars', 0.1), 'arc'));
	assert.deepEqual(painted('stars', 7), painted('stars', 1));
	assert.deepEqual(painted('grid', -3), painted('grid', 0));
});

test('the dots cover the picture at one distance', () => {
	// one in 22 px each way, from half a step in: 14 across, 9 down
	assert.equal(count(painted('dots', 0.5), 'fillRect'), 1 + 14 * 9);
});

test('a view goes into a picture as large as it fits, in the middle', () => {
	assert.deepEqual(fitted({ width: 800, height: 400 }, 1920, 1080), { scale: 2.4, x: 0, y: 60 });
	assert.deepEqual(fitted({ width: 400, height: 800 }, 1000, 1000), { scale: 1.25, x: 250, y: 0 });
	// a view of no size yet divides by nothing
	assert.equal(Number.isFinite(fitted({ width: 0, height: 0 }, 100, 100).scale), true);
});

test('a caption says only what it is asked to', () => {
	const texts = (caption: Parameters<typeof paintCaption>[3]) => {
		const { ctx, calls } = sheet();
		paintCaption(ctx, 1000, 500, caption, INK, 'sans-serif');
		return calls
			.filter((c) => c.startsWith('fillText '))
			.map((c) => c.split(' ').slice(1, -2).join(' '));
	};
	assert.deepEqual(texts({ title: 'Grown', date: 'May 1, 2026', counts: '3 notes', progress: 0 }), [
		'Grown',
		'3 notes',
		'May 1, 2026'
	]);
	assert.deepEqual(texts({ title: '', date: null, counts: null, progress: 0 }), []);
});

test('the line for how far the growth is stays inside the picture', () => {
	const bar = (progress: number) => {
		const { ctx, calls } = sheet();
		paintCaption(ctx, 1000, 500, { title: '', date: null, counts: null, progress }, INK, 'serif');
		return calls.filter((c) => c.startsWith('fillRect ')).map((c) => Number(c.split(' ')[3]));
	};
	assert.deepEqual(bar(0.25), [1000, 250]);
	assert.deepEqual(bar(4), [1000, 1000]);
	assert.deepEqual(bar(-1), [1000, 0]);
});
