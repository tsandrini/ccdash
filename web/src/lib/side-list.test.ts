import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { ProjectCount } from './api/types';
import {
	adopt,
	active,
	ago,
	byAttention,
	byProject,
	byTime,
	countTurn,
	fromMatch,
	going,
	inTurn,
	last,
	matches,
	nest,
	projectKey,
	since,
	when,
	type Kid,
	type SideRow
} from './side-list.ts';

const NOW = new Date(2026, 11, 27, 15, 0).getTime();
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

const row = (id: string, more: Partial<SideRow> = {}): SideRow => ({
	id,
	href: `/sessions/${id}`,
	title: id,
	workspace: 'acme',
	project: 'billing',
	host: 'desk',
	turn: 'rest',
	running: false,
	touched: NOW,
	since: NOW,
	line: '',
	ctx: null,
	private: false,
	kids: [],
	parent: null,
	...more
});
const kid = (id: string, turn: Kid['turn']): Kid => ({
	id,
	title: id,
	agent: true,
	session: 's',
	depth: 0,
	turn,
	line: '',
	running: turn !== 'rest',
	since: NOW,
	started: NOW,
	ended: turn === 'rest' ? NOW : null,
	tools: 0,
	href: ''
});
const count = (project: string | null, n: number, prompted_at = NOW): ProjectCount => ({
	key: `acme/${project ?? ''}`,
	workspace: 'acme',
	project,
	count: n,
	prompted_at
});
const ids = (rows: SideRow[]) => rows.map((r) => r.id);

test('a dot directory is the workspace itself, and outside is one place', () => {
	assert.equal(projectKey({ workspace: 'acme', project: 'billing' }), 'acme/billing');
	assert.equal(projectKey({ workspace: 'acme', project: null }), 'acme/');
	assert.equal(projectKey({ workspace: 'acme', project: '.claude' }), 'acme/');
	assert.equal(projectKey({ workspace: null, project: null }), '-');
});

test('a project has what runs first, both by when you last wrote', () => {
	const rows = [
		row('old', { touched: NOW - DAY }),
		row('runs', { running: true, touched: NOW - 2 * DAY }),
		row('new', { touched: NOW - HOUR }),
		// Claude did something just now; that moves nothing
		row('asks', { turn: 'permission', touched: NOW - 3 * DAY, since: NOW }),
		row('else', { project: 'infra', touched: NOW - 2 * HOUR })
	];
	const [billing, infra] = byProject(rows, [], []);
	assert.deepEqual([billing.key, infra.key], ['acme/billing', 'acme/infra']);
	assert.deepEqual(ids(billing.on), ['runs', 'asks']);
	assert.deepEqual(ids(billing.off), ['new', 'old']);
	assert.equal(billing.touched, NOW - HOUR);
});

test('what the hub counts and the list has not read is told, with its time', () => {
	const rows = [row('a'), row('b')];
	const read = rows.map(({ workspace, project }) => ({ workspace, project }));
	const old = NOW - 40 * DAY;
	const list = byProject(rows, [count('attic', 4, old), count('billing', 9, NOW + DAY)], read);
	assert.deepEqual(
		list.map((p) => [p.key, p.unread, p.touched]),
		[
			['acme/billing', 7, NOW],
			['acme/attic', 4, old]
		]
	);
	// read since the count was made: never less than none
	assert.equal(byProject(rows, [count('billing', 1)], read)[0].unread, 0);
	assert.equal(byProject([], [count('billing', 0)], []).length, 0);
});

test('by time: what runs, then the days', () => {
	const rows = [
		row('month', { touched: NOW - 10 * DAY }),
		row('today', { touched: NOW - HOUR }),
		row('runs', { running: true, touched: NOW - 30 * DAY }),
		row('today2', { touched: NOW - 2 * HOUR })
	];
	assert.deepEqual(
		byTime(rows, NOW).map((p) => [p.name, ids(p.rows)]),
		[
			['Running', ['runs']],
			['Today', ['today', 'today2']],
			['Earlier this month', ['month']]
		]
	);
});

test('by attention: permission first, also of what runs under it, then who waits the longest', () => {
	const rows = [
		row('turn', { turn: 'your_turn', running: true, since: NOW - HOUR }),
		row('turn-asleep', { turn: 'your_turn', since: NOW - DAY }),
		row('under', { turn: 'working', running: true, kids: [kid('k', 'permission')] }),
		row('works', { turn: 'working', running: true }),
		row('open', { running: true }),
		row('rest')
	];
	assert.deepEqual(
		byAttention(rows).map((p) => [p.name, ids(p.rows)]),
		[
			['Needs you', ['under', 'turn-asleep', 'turn']],
			['Working', ['works']],
			['Open', ['open']],
			['Not running', ['rest']]
		]
	);
	assert.deepEqual(byAttention([]), []);
	// at rest itself, but something under it works: no row is in none of the parts
	const [part] = byAttention([row('asleep', { kids: [kid('k', 'working')] })]);
	assert.deepEqual([part.name, ids(part.rows)], ['Working', ['asleep']]);
});

test('a session is under the one it comes from, however far up', () => {
	type S = { id: string; by?: string };
	const all: S[] = [
		{ id: 'top' },
		{ id: 'child', by: 'top' },
		{ id: 'grandchild', by: 'child' },
		{ id: 'orphan', by: 'gone' },
		{ id: 'ended' },
		{ id: 'of-ended', by: 'ended' },
		{ id: 'under-of-ended', by: 'of-ended' }
	];
	const above = (s: S) => all.find((x) => x.id === s.by);
	// neither the session that ended nor the child in the middle has a row of its own
	const listed = new Set(all.filter((s) => s.id !== 'ended' && s.id !== 'child'));
	const { tops, under } = nest(all, above, listed);
	assert.deepEqual(
		tops.map((s) => s.id),
		['top', 'orphan', 'of-ended']
	);
	assert.deepEqual(
		[...under].map(([id, kids]) => [id, kids.map((s) => s.id)]),
		[
			['top', ['child']],
			['child', ['grandchild']],
			['of-ended', ['under-of-ended']]
		]
	);
});

test('the counters count sessions and what runs under them', () => {
	const rows = [
		row('a', { turn: 'working', kids: [kid('k1', 'working'), kid('k2', 'rest')] }),
		row('b', { kids: [kid('k3', 'working')] })
	];
	assert.equal(countTurn(rows, 'working'), 3);
	assert.equal(countTurn(rows, 'permission'), 0);
	assert.equal(inTurn(rows[1], 'working'), true);
	assert.equal(active(rows[1]), true);
	assert.equal(active(row('c', { kids: [kid('k', 'rest')] })), false);
});

test('a search finds the title, the place and what runs under, in any order', () => {
	const r = row('1', { title: 'Výpadek radaru', kids: [kid('Read the logs', 'rest')] });
	assert.equal(matches(r, ['radar', 'vypadek']), true);
	assert.equal(matches(r, ['billing', 'logs']), true);
	assert.equal(matches(r, ['radar', 'nothing']), false);
	assert.equal(matches(r, []), true);
});

test('times in one unit', () => {
	const of = [30_000, 5 * 60_000, 3 * HOUR, 13 * DAY, 15 * DAY, 60 * DAY];
	assert.deepEqual(of.map(ago), ['now', '5m', '3h', '13d', '2w', '8w']);
	const at = (days: number) => when(NOW - days * DAY, NOW);
	assert.deepEqual([0, 1, 3, 20, 40, 400].map(at), [
		'Today',
		'Yesterday',
		'This week',
		'Earlier this month',
		'November',
		'November 2025'
	]);
	assert.equal(when(new Date(2026, 11, 26, 23, 59).getTime(), NOW), 'Yesterday');
});

test('a match far into a line is cut to where it is', () => {
	assert.deepEqual(fromMatch(['one two three four five ', 'hit', ' after\nit']), [
		'…four five ',
		'hit',
		' after it'
	]);
	assert.deepEqual(fromMatch(['short ', 'hit', '']), ['short ', 'hit', '']);
	assert.deepEqual(fromMatch(['a b c pre', 'hit']), ['…c pre', 'hit']);
	assert.deepEqual(fromMatch(['', 'hit']), ['', 'hit']);
});

test('one that is done stays with those at work while one under it goes', () => {
	const at = (id: string, turn: Kid['turn'], depth: number) => ({ ...kid(id, turn), depth });
	const kids = [
		at('done', 'rest', 0),
		at('holds', 'rest', 0),
		at('holds too', 'rest', 1),
		at('goes', 'working', 2),
		at('done as well', 'rest', 1),
		at('asks', 'permission', 0)
	];
	assert.deepEqual(
		going(kids).map((k) => k.id),
		['holds', 'holds too', 'goes', 'asks']
	);
});

test('what outlives the session that started it is under that one', () => {
	const child = row('child', {
		running: true,
		turn: 'working',
		parent: 'over',
		kids: [kid('sub', 'working')]
	});
	const stray = row('stray', { running: true, parent: 'unknown' });
	const got = adopt([child, stray], [row('over'), row('other')]);
	assert.deepEqual(
		got.map((r) => r.id),
		['stray', 'over', 'other']
	);
	assert.deepEqual(
		got[1].kids.map((k) => [k.id, k.depth, k.agent]),
		[
			['child', 0, false],
			['sub', 1, true]
		]
	);
	assert.ok(active(got[1]));
	assert.deepEqual(got[2].kids, []);
});

test('an idle one that still runs keeps the earlier session it is under in sight', () => {
	const idle = row('idle', { running: true, parent: 'over' });
	const [over] = adopt([idle], [row('over')]);
	assert.equal(over.kids[0].turn, 'rest');
	assert.ok(active(over));
	assert.ok(!active(row('quiet', { kids: [kid('done', 'rest')] })));
});

test('a session that was done before your last prompt is not under it any more', () => {
	const session = (id: string, ended: number | null, depth = 0, running = false): Kid => ({
		...kid(id, ended === null ? 'working' : 'rest'),
		agent: false,
		depth,
		ended,
		running
	});
	const kids = [
		{ ...kid('sub', 'rest'), ended: NOW - DAY },
		session('old', NOW - DAY),
		session('above', NOW - DAY),
		session('works', null, 1, true),
		session('idle', NOW - DAY, 0, true),
		session('new', NOW)
	];
	const names = (list: Kid[]) => list.map((k) => k.id);
	assert.deepEqual(names(since(kids, NOW - HOUR)), ['sub', 'above', 'works', 'new']);
	assert.deepEqual(names(since(kids, NOW - HOUR, true)), ['sub', 'above', 'works', 'idle', 'new']);
});

test('a chain is followed to its end, and a circle is not followed for ever', () => {
	const to: Record<string, string> = { a: 'b', b: 'c', x: 'y', y: 'x' };
	const next = (s: { id: string }) => (to[s.id] ? { id: to[s.id] } : undefined);
	assert.equal(last({ id: 'a' }, next).id, 'c');
	assert.equal(last({ id: 'c' }, next).id, 'c');
	assert.equal(last({ id: 'x' }, next).id, 'y');
});
