// What the panel asks the hub's lists, and the choices of their filters.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { facetOptions, joined, orderQuery, pageQuery } from './list.ts';

test('a page is its limit and offset', () => {
	assert.deepEqual(pageQuery(1, 25), { limit: 25, offset: 0 });
	assert.deepEqual(pageQuery(4, 50), { limit: 50, offset: 150 });
	assert.deepEqual(pageQuery(0, 25), { limit: 25, offset: 0 });
});

test("a sorting is the list's own when the list does not know it", () => {
	const known = ['made', 'title'];
	assert.deepEqual(orderQuery('-made', known), { order_by: 'made', order_dir: 'desc' });
	assert.deepEqual(orderQuery('title,-made', known), { order_by: 'title', order_dir: 'asc' });
	assert.deepEqual(orderQuery('', known), {});
	assert.deepEqual(orderQuery('-where', known), {});
});

test('a picked choice stays listed when nothing has it', () => {
	const counted = [
		{ value: 'ws/b', count: 2 },
		{ value: 'ws/a', count: 1 }
	];
	const label = (value: string) => value.slice(3).toUpperCase();
	assert.deepEqual(facetOptions(counted, ['ws/b', 'ws/z'], label), [
		{ value: 'ws/a', label: 'A', count: 1 },
		{ value: 'ws/b', label: 'B', count: 2 },
		{ value: 'ws/z', label: 'Z', count: 0 }
	]);
});

test('a row both pages have is there once', () => {
	assert.deepEqual(joined(['a', 'b'], ['b', 'c'], String), ['a', 'b', 'c']);
});
