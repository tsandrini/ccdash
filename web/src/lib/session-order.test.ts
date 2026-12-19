// The Sessions page's orders: sessions with equal keys keep their places.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Session } from './api/types.ts';
import { orders, SESSION_SORTS } from './session-order.ts';

type Times = Pick<
	Session,
	'id' | 'host' | 'title' | 'started_at' | 'activity_since' | 'last_event_at'
>;
const session = (id: string, started_at: number, at: number, host = 'desk') =>
	({
		id,
		host,
		title: 'same',
		started_at,
		activity_since: at,
		last_event_at: at
	}) as Times as Session;
const ORDERS = orders((s) => s.title ?? s.id);
const ids = (list: Session[]) => list.map((s) => `${s.id}@${s.host}`);

/** Every order the hub may send `list` in. */
function arrangements<T>(list: T[]): T[][] {
	if (list.length < 2) return [list];
	return list.flatMap((first, i) =>
		arrangements(list.filter((_, j) => j !== i)).map((rest) => [first, ...rest])
	);
}

test('sessions stamped with one time are listed the same whatever order they come in', () => {
	// as after a hub restart of before 2026-12-19: every parked session since then
	const stamped = [
		session('c', 300, 9_000),
		session('a', 100, 9_000),
		session('b', 200, 9_000),
		session('b', 200, 9_000, 'laptop'),
		session('d', 200, 9_000)
	];
	for (const [sort] of SESSION_SORTS) {
		const listed = new Set(
			arrangements(stamped).map((sent) => ids(sent.sort(ORDERS[sort])).join(' '))
		);
		assert.equal(listed.size, 1, `${sort}: ${[...listed].join(' | ')}`);
	}
});

test("equal keys fall to the start in the order's direction, then the id, then the machine", () => {
	const tied = [
		session('b', 200, 9_000, 'laptop'),
		session('c', 300, 9_000),
		session('d', 200, 9_000),
		session('b', 200, 9_000),
		session('a', 100, 9_000)
	];
	const oldestFirst = ['a@desk', 'b@desk', 'b@laptop', 'd@desk', 'c@desk'];
	const newestFirst = ['c@desk', 'b@desk', 'b@laptop', 'd@desk', 'a@desk'];
	assert.deepEqual(ids([...tied].sort(ORDERS.latest)), newestFirst);
	assert.deepEqual(ids([...tied].sort(ORDERS.newest)), newestFirst);
	assert.deepEqual(ids([...tied].sort(ORDERS.longest)), oldestFirst);
	assert.deepEqual(ids([...tied].sort(ORDERS.oldest)), oldestFirst);
	assert.deepEqual(ids([...tied].sort(ORDERS.name)), oldestFirst);
	assert.deepEqual(ids([...tied].sort(ORDERS.machine)), [
		'a@desk',
		'b@desk',
		'd@desk',
		'c@desk',
		'b@laptop'
	]);
});

test('the key of an order decides before the tie-break does', () => {
	const [early, late] = [session('z', 900, 1_000), session('a', 100, 2_000)];
	assert.deepEqual(ids([early, late].sort(ORDERS.latest)), ['a@desk', 'z@desk']);
	assert.deepEqual(ids([late, early].sort(ORDERS.longest)), ['z@desk', 'a@desk']);
});
