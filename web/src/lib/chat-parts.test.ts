import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Item } from './api/types';
import { parts } from './chat-parts.ts';

const item = (id: number, kind: Item['kind'], more = {}) => ({ id, kind, at: id, ...more }) as Item;
const tool = (id: number, name = 'Bash') => item(id, 'tool', { name, summary: '' });
const keys = (items: Item[], eventOf: (i: Item) => string | null = () => null) =>
	parts(items, 0, eventOf).map((p) => p.key);

test('subagents that finish between two messages are one part after the steps', () => {
	const got = parts(
		[tool(1), item(2, 'subagent'), tool(3), item(4, 'subagent'), item(5, 'message'), tool(6)],
		3,
		() => null
	);
	assert.deepEqual(
		got.map((p) => [p.key, 'items' in p ? p.items.length : 1]),
		[
			['s', 2],
			['a2', 2],
			['i5', 1],
			['s6', 1]
		]
	);
	assert.equal(got[0].kind === 'steps' && got[0].omitted, 3);
	assert.equal(got[3].kind === 'steps' && got[3].omitted, 0);
});

test('a message ends a group of subagents', () => {
	assert.deepEqual(keys([item(1, 'subagent'), item(2, 'message'), item(3, 'subagent')]), [
		'a1',
		'i2',
		'a3'
	]);
});

test('a worktree card stands between the steps and does not split the subagents', () => {
	const made = (i: Item) => (i.id === 3 ? 'made' : null);
	assert.deepEqual(
		keys([tool(1), item(2, 'subagent'), tool(3), tool(4), item(5, 'subagent')], made),
		['s', 'w3', 's4', 'a2']
	);
});

test('the first steps stay the same part when their first ones are left out', () => {
	assert.deepEqual(keys([tool(1), tool(2)]), keys([tool(2), tool(3)]));
});
