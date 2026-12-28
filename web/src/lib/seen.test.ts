import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Item } from './api/types';
import { isProposing, isShowing, seenIn, thumb } from './seen.ts';

const read = (id: number, ...pictures: string[]) =>
	({
		kind: 'tool',
		id,
		at: id * 10,
		name: 'Read',
		summary: '',
		ms: null,
		ok: true,
		pictures: pictures.map((p) => ({ id: p, name: `${p}.png`, width: 4, height: 2 }))
	}) as Item;

test('a picture looked at twice in a run is there once, where it was first', () => {
	const task = { kind: 'task', id: 9, at: 1, subject: 'x', status: 'pending' } as Item;
	const plain = { ...read(3), pictures: undefined } as Item;
	assert.deepEqual(
		seenIn([read(1, 'a', 'b'), task, plain, read(2, 'b', 'c')]).map((p) => [p.id, p.at]),
		[
			['a', 10],
			['b', 10],
			['c', 20]
		]
	);
	assert.deepEqual(seenIn([]), []);
});

test('a thumbnail keeps the proportions within bounds', () => {
	assert.deepEqual(thumb(1600, 800, 100), { width: 200, height: 100 });
	assert.deepEqual(thumb(9000, 100, 100), { width: 250, height: 100 });
	assert.deepEqual(thumb(400, 9000, 100), { width: 45, height: 100 });
	// a favicon is not blown up, and can still be hit
	assert.deepEqual(thumb(16, 16, 100), { width: 44, height: 44 });
	assert.deepEqual(thumb(null, 5, 100), { width: 150, height: 100 });
});

test('a call that showed a file is told from the others', () => {
	const call = (name: string, ok = true) => ({ ...read(1), name, ok }) as Item;
	assert.ok(isShowing(call('mcp__plugin_ccdash_ccdash__file_show')));
	assert.ok(isShowing(call('SendUserFile')));
	assert.ok(!isShowing(call('SendUserFile', false)));
	assert.ok(!isShowing(call('Read')));
});

test('a call that proposed is hidden only where a line stands for it', () => {
	const call = (summary: string, ok = true) =>
		({ ...read(1), name: 'mcp__plugin_ccdash_ccdash__harness_propose', summary, ok }) as Item;
	const lines = new Set(['release']);
	assert.ok(isProposing(call('release'), lines));
	assert.ok(!isProposing(call('commits'), lines), 'from before the hub kept proposals');
	assert.ok(!isProposing(call('release', false), lines), 'refused: there is none');
	assert.ok(!isProposing(call('release'), new Set()));
});
