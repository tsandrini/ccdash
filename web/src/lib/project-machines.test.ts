import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { DirectoryFacts, ProjectMachine } from './api/types.ts';
import {
	makerOf,
	projectLine,
	projectRows,
	projectRowsProblem,
	thereText
} from './project-machines.ts';

const facts = (rest: Partial<DirectoryFacts> = {}): DirectoryFacts => ({
	exists: true,
	other: false,
	git: true,
	directories: [],
	more: false,
	unfit: 0,
	real: null,
	repo: { remotes: ['github.com/me/shop'], first: null, empty: false },
	...rest
});

const machine = (
	host: string,
	state: ProjectMachine['state'],
	rest: Partial<ProjectMachine> = {}
): ProjectMachine => ({
	host,
	connected: state !== 'waiting',
	state,
	path: '/home/me/code/acme/shop',
	facts: state === 'there' ? facts() : null,
	problem: state === 'waiting' ? 'not connected' : null,
	sync: null,
	alike: null,
	...rest
});

const by = (rows: ReturnType<typeof projectRows>) =>
	rows.map((r) => [r.host, r.on, r.fixed, r.asks, r.body]);

test('a new project is made on one machine, unless the owner ticks more', () => {
	const machines = [
		machine('desk', 'not_there'),
		machine('lap', 'not_there'),
		machine('off', 'waiting'),
		machine('pi', 'not_there', { problem: 'a file is there' })
	];
	assert.equal(makerOf(machines, 'lap'), 'lap');
	assert.equal(makerOf(machines, 'off'), 'desk', 'one that is off makes nothing');
	assert.equal(makerOf([], 'lap'), '');
	const rows = projectRows(machines, '', 'lap', {});
	assert.deepEqual(by(rows), [
		['desk', false, false, false, null],
		['lap', true, false, false, 'make'],
		['off', false, true, false, null],
		['pi', false, true, false, null]
	]);
	assert.match(rows[0].text, /clone it there later/);
	assert.match(rows[2].text, /will count as the project/, 'said, not left to be found out');
	assert.match(rows[3].text, /a file is there/);
	assert.equal(projectRowsProblem(rows), '');
	const two = projectRows(machines, '', 'lap', { desk: 'make' });
	assert.match(two[0].text, /a repository of its own, apart from lap/);
	const none = projectRows(machines, '', 'lap', { lap: 'no' });
	assert.match(projectRowsProblem(none), /has to have it/);
});

test('a directory of the name is asked about, and makes the project when it is it', () => {
	const machines = [machine('desk', 'not_there'), machine('lap', 'there')];
	const rows = projectRows(machines, '', 'desk', {});
	assert.deepEqual(by(rows)[1], ['lap', false, false, true, null]);
	assert.match(rows[1].text, /there is already a git repository, github\.com\/me\/shop/);
	assert.match(projectRowsProblem(rows), /what lap has is this project/);
	// NOTE: there is a repository then: none is made beside it
	const said = projectRows(machines, '', 'desk', { lap: 'use' });
	assert.deepEqual(by(said), [
		['desk', false, false, false, null],
		['lap', true, false, false, 'use']
	]);
	assert.equal(projectRowsProblem(said), '');
});

test('the sync brings it, and the same repository needs no word', () => {
	const sync = { unit: 'acme/shop', why: null };
	const own = { unit: null, why: 'this machine does not sync its workspaces' };
	const machines = [
		machine('desk', 'not_there', { sync }),
		machine('lap', 'not_there', { sync }),
		machine('off', 'waiting', { sync }),
		machine('solo', 'not_there', { sync: own })
	];
	const rows = projectRows(machines, '', 'lap', { desk: 'make' });
	assert.deepEqual(by(rows), [
		['desk', true, true, false, null],
		['lap', true, false, false, 'make'],
		['off', true, true, false, null],
		['solo', false, false, false, null]
	]);
	assert.match(rows[0].text, /comes with the workspace sync/);
	assert.equal(rows[3].files?.text, 'own files');

	const alike = (same: boolean | null) => ({ host: 'desk', same });
	const there = [
		machine('desk', 'there', { sync }),
		machine('lap', 'there', { sync, alike: alike(true) }),
		machine('pi', 'there', { sync: own, alike: alike(true) }),
		machine('solo', 'there', { sync: own, alike: alike(false) }),
		machine('old', 'there', { sync: own, alike: alike(null), facts: null, connected: false })
	];
	const existing = projectRows(there, 'desk', '', {});
	assert.deepEqual(by(existing), [
		['desk', true, true, false, 'use'],
		['lap', true, true, false, null],
		['pi', true, true, false, 'use'],
		['solo', false, false, true, null],
		['old', false, false, true, null]
	]);
	assert.match(existing[2].text, /the same repository as on desk/);
	assert.match(existing[3].text, /not the one on desk/);
	assert.match(existing[4].text, /when it last said/);
	assert.match(projectRowsProblem(existing), /solo and old/);
});

test('what a machine has is said in words', () => {
	const of = (rest: Partial<DirectoryFacts>) =>
		thereText(machine('a', 'there', { facts: facts(rest) }));
	assert.equal(of({}), 'a git repository, github.com/me/shop');
	assert.match(of({ repo: { remotes: [], first: null, empty: true } }), /without a commit/);
	assert.match(of({ repo: { remotes: [], first: 'a1', empty: false } }), /without a remote/);
	assert.equal(of({ repo: null }), 'a git repository', 'an older collector says no more');
	assert.match(of({ git: false, repo: null }), /without git, no directories in it/);
	assert.equal(projectLine(machine('a', 'not_there')).tone, 'quiet');
	const other = machine('a', 'there', { alike: { host: 'desk', same: false } });
	assert.deepEqual(projectLine(other).tone, 'wrong');
});
