// Sessions with equal keys keep their places.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Session } from './api/types.ts';
import { older } from './session-order.ts';

const session = (id: string, started_at: number, host = 'desk') =>
	({ id, host, started_at }) as Session;
const ids = (list: Session[]) => list.map((s) => `${s.id}@${s.host}`);

test('the start decides, then the id, then the machine', () => {
	const tied = [
		session('b', 200, 'laptop'),
		session('c', 300),
		session('d', 200),
		session('b', 200),
		session('a', 100)
	];
	const listed = ['a@desk', 'b@desk', 'b@laptop', 'd@desk', 'c@desk'];
	assert.deepEqual(ids([...tied].sort(older)), listed);
	assert.deepEqual(ids([...tied].reverse().sort(older)), listed);
});
