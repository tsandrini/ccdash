import assert from 'node:assert/strict';
import { test } from 'node:test';
import { cssOf, dragged, limitsOf, sizeOf, stepped, within } from './sizes.ts';

test('a kept size is a length in rem; anything else is none', () => {
	assert.equal(sizeOf('20.625'), 20.625);
	for (const junk of [null, '', '0', '-3', 'wide', 'NaN', 'Infinity', '100000'])
		assert.equal(sizeOf(junk), undefined, String(junk));
});

test('the limits follow the text size and what the rest of the row keeps', () => {
	assert.deepEqual(limitsOf({ min: 11, max: 28, keep: 38 }, 1440, 16), { min: 176, max: 448 });
	assert.deepEqual(limitsOf({ min: 11, max: 28, keep: 38 }, 1024, 16), { min: 176, max: 416 });
	assert.deepEqual(limitsOf({ min: 10 }, 1000, 20), { min: 200, max: Infinity });
});

test('with no room for both, the column has its least', () => {
	assert.deepEqual(limitsOf({ min: 20, keep: 24 }, 500, 16), { min: 320, max: 320 });
	assert.equal(within(900, { min: 320, max: 320 }), 320);
});

test('the browser holds a kept size to the same bounds', () => {
	assert.equal(
		cssOf(20, { min: 11, max: 28, keep: 38 }),
		'max(11rem, min(20rem, 28rem, 100% - 38rem))'
	);
	assert.equal(cssOf(20, { min: 14 }), 'max(14rem, 20rem)');
});

test('a drag moves the edge with the pointer, whichever side it is on', () => {
	assert.equal(dragged(240, 'right', 30, 5), 270);
	assert.equal(dragged(500, 'left', -30, 5), 530);
	assert.equal(dragged(400, 'top', 5, -30), 430);
});

test('the arrows move the edge where they point, Shift further, Home and End to the limits', () => {
	const limits = { min: 176, max: 448 };
	const go = (key: string, shift = false, edge: 'left' | 'right' | 'top' = 'right') =>
		stepped(key, shift, 240, edge, limits, 16);
	assert.equal(go('ArrowRight'), 256);
	assert.equal(go('ArrowLeft'), 224);
	assert.equal(go('ArrowRight', true), 304);
	assert.equal(go('ArrowRight', false, 'left'), 224);
	assert.equal(go('ArrowUp', false, 'top'), 256);
	assert.equal(go('Home'), 176);
	assert.equal(go('End'), 448);
	assert.equal(go('ArrowUp'), undefined);
	assert.equal(go('a'), undefined);
	assert.equal(stepped('ArrowLeft', true, 200, 'right', limits, 16), 176);
	assert.equal(stepped('End', false, 200, 'right', { min: 48, max: Infinity }, 16), undefined);
});
