import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Lane } from './api/types';
import { bare, bars, headline, hours, opening, spots, threads, troubles } from './now.ts';

const NOW = new Date(2027, 0, 1, 15, 0).getTime();
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

test('the headline says what waits, then what works', () => {
	assert.deepEqual(headline(0, 0), ['Nothing waits for you.', 'No session is at work.']);
	assert.deepEqual(headline(0, 1), ['Nothing waits for you.', 'One session is at work.']);
	assert.deepEqual(headline(1, 0), ['One thing waits for you.', '']);
	assert.deepEqual(headline(2, 1), ['Two things wait for you,', 'one session is at work.']);
	assert.deepEqual(headline(12, 3), ['12 things wait for you,', 'three sessions are at work.']);
});

test('a reply opens with its first sentence, not with a heading, a table or code', () => {
	assert.equal(
		opening('# Done\n\nBoth **fixes** are in `radar_deploy`.\n\nMore.'),
		'Both fixes are in radar_deploy.'
	);
	assert.equal(opening('| a | b |\n|---|---|\n\n- first\n- second'), 'first second');
	assert.equal(opening('```sh\nls\n```\n\nRun [this](https://x.y).'), 'Run this.');
	assert.equal(opening('```sh\nnever closed'), '');
	assert.equal(opening(null), '');
	assert.equal(bare('`just up` in mp_data_0'), 'just up in mp_data_0');
});

const thread = (id: string, age: number, more: object = {}) => ({
	session: id,
	touched: NOW - age,
	draft: null,
	trees: [] as string[],
	issue: null,
	...more
});

test('a conversation is gone on with while it is fresh, or open and not old', () => {
	const { go, old } = threads(
		[
			thread('week', 8 * DAY, { draft: 'begun' }),
			thread('fresh', HOUR),
			thread('quiet', 4 * DAY),
			thread('open', 5 * DAY, { trees: ['a'] }),
			thread('claims', 4 * DAY, { issue: 'x' }),
			thread('month', 30 * DAY)
		],
		NOW
	);
	assert.deepEqual(
		go.map((t) => t.session),
		['fresh', 'claims', 'open']
	);
	assert.deepEqual(
		old.map((t) => t.session),
		['month', 'week']
	);
});

test('the places worked in last come once each, the last one first', () => {
	const at = (workspace: string | null, project: string | null, touched: number) => ({
		workspace,
		project,
		touched
	});
	const all = [
		at('acme', 'billing', 3),
		at('acme', null, 5),
		at(null, null, 9),
		at('acme', 'billing', 7),
		at('home', 'billing', 1)
	];
	assert.deepEqual(spots(all, 5), [
		{ workspace: 'acme', project: 'billing' },
		{ workspace: 'acme', project: null },
		{ workspace: 'home', project: 'billing' }
	]);
	assert.equal(spots(all, 2).length, 2);
});

const lane = (id: string, segments: Lane['segments']) => ({ id, label: id, segments });

test('a bar is cut to the span and leaves rest out', () => {
	const from = NOW - 10 * HOUR;
	const day = bars(
		[
			lane('a', [
				[from - HOUR, from + HOUR, 'working'],
				[from + HOUR, from + 2 * HOUR, 'your_turn'],
				[from + 2 * HOUR, NOW, 'parked']
			]),
			lane('b', [[from + 5 * HOUR, from + 8 * HOUR, 'working']]),
			lane('idle', [[from, NOW, 'your_turn']]),
			lane('before', [[from - 2 * HOUR, from - HOUR, 'working']])
		],
		from,
		NOW,
		1
	);
	assert.deepEqual(day, {
		bars: [
			{
				id: 'b',
				label: 'b',
				worked: 3 * HOUR,
				parts: [{ left: 50, width: 30, activity: 'working' }]
			}
		],
		more: 1,
		worked: 4 * HOUR
	});
});

test('hours are marked where they fall', () => {
	const marks = hours(NOW - DAY, NOW, 6);
	assert.deepEqual(
		marks.map((m) => new Date(m.at).getHours()),
		[18, 0, 6, 12]
	);
	assert.equal(marks[0].left, 12.5);
});

test('a machine says what is wrong with it', () => {
	const disk = (path: string, used: number) => ({ path, used, avail: 100 - used, total: 100 });
	const m = { disks: [disk('/', 91), disk('/home', 40)], battery: null, reboot_pending: null };
	assert.deepEqual(troubles(m), ['/ is 91% full']);
	const low = { pct: 9.6, status: 'Discharging', ac: false };
	assert.deepEqual(troubles({ disks: [], battery: low, reboot_pending: true }), [
		'battery at 10%',
		'wants a reboot'
	]);
	assert.deepEqual(
		troubles({ disks: [], battery: { ...low, ac: true }, reboot_pending: false }),
		[]
	);
	assert.deepEqual(troubles(null), []);
});
