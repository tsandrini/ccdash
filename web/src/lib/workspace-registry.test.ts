import assert from 'node:assert/strict';
import { test } from 'node:test';
import type {
	DirectoryFacts,
	MachineState,
	WorkspaceCard,
	WorkspaceMachine,
	WorkspaceStakes
} from './api/types.ts';
import {
	besideOthers,
	directoryProblem,
	factsText,
	firstHost,
	identifierOf,
	identifierProblem,
	insideText,
	joinDir,
	isQuestion,
	lastOf,
	likelyProjects,
	machineConfirm,
	machineLine,
	nameProblem,
	newRows,
	parentDir,
	placeIn,
	rowsProblem,
	sentence,
	stakeRows
} from './workspace-registry.ts';

const machine = (host: string, state: MachineState, rest: Partial<WorkspaceMachine> = {}) =>
	({
		host,
		connected: state !== 'waiting',
		state,
		path: '/home/me/code/acme',
		facts: null,
		problem: null,
		sync: null,
		in_common: null,
		...rest
	}) satisfies WorkspaceMachine;

const has = (...names: string[]): DirectoryFacts => ({
	exists: true,
	other: false,
	git: false,
	directories: names.map((name) => ({ name, git: true })),
	more: false,
	unfit: 0,
	real: null,
	repo: null
});

const card = (id: string, usual: string, hosts: string[], archived = false): WorkspaceCard => ({
	id,
	name: id,
	usual,
	added_at: 1,
	archived_at: archived ? 2 : null,
	projects: 0,
	notes: 0,
	machines: hosts.map((host) => machine(host, 'in_use', { path: `/home/me/${id}` }))
});

test('a path is walked up to the home, the root or a drive, and down again', () => {
	assert.equal(parentDir('~/code/acme'), '~/code');
	assert.equal(parentDir('~/code/'), '~');
	assert.equal(parentDir('~'), null);
	assert.equal(parentDir('/srv/x'), '/srv');
	assert.equal(parentDir('/srv'), '/');
	assert.equal(parentDir('/'), null);
	assert.equal(parentDir('C:/work'), 'C:/');
	assert.equal(parentDir('C:/'), null);
	assert.equal(joinDir('/', 'srv'), '/srv');
	assert.equal(joinDir('~/code/', 'acme'), '~/code/acme');
	assert.equal(lastOf('~/code/acme/'), 'acme');
});

test('a new workspace is offered beside the ones its machine has', () => {
	const cards = [
		card('old', '/srv/old', ['desk'], true),
		card('acme', '~/code/acme', ['desk']),
		card('rooted', 'rooted', ['lap'])
	];
	assert.equal(besideOthers(cards, 'desk'), '~/code');
	assert.equal(besideOthers(cards, 'lap'), '/home/me');
	assert.equal(besideOthers(cards, 'new'), '~/code', 'where the others usually are');
	assert.equal(besideOthers([], 'new'), '~');
	assert.equal(firstHost(['new', 'desk'], null, cards), 'desk');
	assert.equal(firstHost(['new', 'desk'], 'new', cards), 'new');
	assert.equal(firstHost(['new'], 'gone', cards), 'new');
	assert.equal(firstHost([], null, cards), '');
});

test('a name and an identifier are refused as the hub refuses them', () => {
	const cards = [
		{ ...card('acme', '~/acme', []), name: 'Acme, s.r.o.' },
		card('old', '~/old', [], true)
	];
	assert.equal(nameProblem(' My clients ', cards), '');
	assert.match(nameProblem('acme, S.R.O.', cards), /There is a workspace Acme, s\.r\.o\. already/);
	assert.match(nameProblem('ACME', cards), /already/, 'no name is another one’s identifier');
	assert.match(nameProblem('old', cards), /restore it instead/);
	assert.match(nameProblem(' ', cards), /needs a name/);
	assert.match(nameProblem('x'.repeat(61), cards), /60 characters/);
	assert.equal(nameProblem('ACME', cards, 'acme'), '', 'its own in other letters');
	assert.equal(identifierProblem('clients', cards), '');
	assert.match(identifierProblem('a b', cards), /Letters, digits/);
	assert.match(identifierProblem('.x', cards), /Letters, digits/);
	assert.match(identifierProblem('Acme', cards), /already/);
});

test('a directory is a workspace by its own name', () => {
	const cards = [card('acme', '~/acme', [])];
	assert.equal(directoryProblem('clients', cards), '');
	assert.match(directoryProblem('Moje projekty', cards), /“Moje projekty” can be no identifier/);
	assert.match(directoryProblem('acme', cards), /There is a workspace acme already/);
	assert.equal(placeIn('~/work', 'acme'), '~/work/acme');
	assert.equal(placeIn('~/work/acme', 'acme'), '~/work/acme');
	assert.equal(placeIn('C:/', 'acme'), 'C:/acme');
});

test('an identifier is made of a name', () => {
	assert.equal(identifierOf(' PesekMudra '), 'PesekMudra', 'kept where it can be one');
	assert.equal(identifierOf('Acme, s.r.o.'), 'acme-s.r.o');
	assert.equal(identifierOf('Moje  projekty / Škoda'), 'moje-projekty-skoda');
	assert.equal(identifierOf('…'), '');
});

test('a new directory is made on every machine but where there is one', () => {
	const machines = [
		machine('desk', 'not_there'),
		machine('lap', 'found', { facts: has('taxes') }),
		machine('off', 'waiting', { problem: 'not connected' }),
		machine('old', 'waiting', { connected: true, problem: 'its ccdash is too old' }),
		machine('pi', 'found', { problem: 'it lies in the workspace other' })
	];
	const rows = newRows(machines, '', 'desk', {});
	const on = (all: typeof rows) => all.filter((r) => r.on).map((r) => r.host);
	assert.deepEqual(on(rows), ['desk', 'off']);
	assert.deepEqual(rows[1].asks && rows[1].body, null, 'nothing is said of it yet');
	assert.match(rows[1].text, /already there: 1 git repository/);
	assert.match(rowsProblem(rows, machines), /directory on lap is this workspace/);
	assert.deepEqual(rows[2].body, { do: 'make' });
	assert.ok(rows[3].fixed && !rows[3].body && /too old/.test(rows[3].text));
	assert.ok(rows[4].fixed && !rows[4].asks, 'it can be none, so nobody is asked');

	const said = newRows(machines, '', 'desk', { lap: { do: 'leave_out' }, off: 'skip' });
	assert.deepEqual(on(said), ['desk']);
	assert.deepEqual([said[1].body, said[2].body], [{ do: 'leave_out' }, null]);
	assert.equal(rowsProblem(said, machines), '');

	const none = newRows(machines, '', 'desk', { desk: 'skip', lap: { do: 'leave_out' } });
	assert.match(rowsProblem(none, machines), /has to have it/, 'one that is off is not enough');

	const other = newRows(machines, '', 'desk', { lap: { do: 'use', path: '~/work' } });
	assert.deepEqual([other[1].path, other[1].on, other[1].asks], ['~/work', true, false]);
	assert.deepEqual(other[1].untick, { do: 'leave_out' });
	const made = newRows(machines, '', 'desk', { desk: { do: 'make', path: '~/work/acme' } });
	assert.deepEqual([made[0].path, made[0].text], ['~/work/acme', 'will be made']);
	assert.deepEqual(made[0].body, { do: 'make', path: '~/work/acme' });
});

test('an existing directory is where it was picked, and the sync brings it to the rest', () => {
	const sync = { unit: 'acme', why: null };
	const machines = [
		machine('desk', 'found', { facts: has('shop'), sync }),
		machine('lap', 'not_there', { sync }),
		machine('tab', 'found', { facts: has('shop'), sync }),
		machine('solo', 'not_there', { sync: { unit: null, why: 'does not sync' } }),
		machine('pi', 'found', {
			facts: has('x'),
			in_common: { host: 'desk', of: 1, shared: 0 }
		})
	];
	const rows = newRows(machines, 'desk', 'desk', { pi: { do: 'use' } });
	assert.deepEqual(
		rows.map((r) => [r.host, r.on, r.fixed, r.body]),
		[
			['desk', true, true, { do: 'use' }],
			['lap', true, true, null],
			['tab', true, true, null],
			['solo', false, false, null],
			['pi', true, false, { do: 'use' }]
		]
	);
	assert.match(rows[1].text, /comes with the workspace sync/);
	assert.match(rows[4].text, /none of desk's 1 in it/);
	assert.equal(rowsProblem(rows, machines), '');
});

test('what can be done on a machine follows how the workspace stands there', () => {
	const acts = (state: MachineState, rest = {}) => machineLine(machine(state, state, rest)).acts;
	assert.deepEqual(acts('in_use'), ['leave_out']);
	assert.equal(acts('missing')[0], 'pick');
	assert.equal(acts('found')[0], 'use');
	assert.equal(acts('found', { problem: 'it lies in x' }).includes('use'), false);
	assert.equal(acts('not_there')[0], 'make');
	assert.deepEqual(acts('left_out'), ['ask']);
	assert.deepEqual(acts('waiting'), ['make', 'leave_out']);
	assert.deepEqual(acts('waiting', { connected: true }), [], 'too old to be asked');
	assert.equal(isQuestion(machine('a', 'found')), true);
	assert.equal(isQuestion(machine('a', 'found', { problem: 'x' })), false);
	assert.match(factsText({ ...has('a'), unfit: 2 }), /1 git repository, 2 left out: a space/);
});

test('what a machine is told to do is said before it does it', () => {
	const use = machineConfirm('use', machine('lap', 'found', { facts: has('shop') }), 'Acme');
	assert.equal(use.title, 'Use the directory on lap as Acme?');
	assert.match(use.lines[0], /\/home\/me\/code\/acme is Acme on lap .*: 1 git repository\./);
	const later = machineConfirm('make', machine('off', 'waiting'), 'Acme');
	assert.match(later.lines[0], /when it connects, unless something is there/);
	assert.equal(later.button, 'Make it when it connects');
	assert.match(machineConfirm('make', machine('a', 'not_there'), 'Acme').lines[0], /^a makes/);
	const said = (state: MachineState) =>
		machineConfirm('leave_out', machine('a', state), 'Acme').lines[0];
	assert.match(said('in_use'), /get no notes of Acme any more/);
	assert.match(said('found'), /is not asked about Acme any more/);
	assert.match(machineConfirm('ask', machine('a', 'to_make'), 'Acme').title, /^Do not make/);
	assert.match(machineConfirm('ask', machine('a', 'left_out'), 'Acme').title, /^Bring Acme back/);
});

test('what a deletion takes is said in figures, and nothing of what there is none of', () => {
	const stakes: WorkspaceStakes = {
		projects: 1,
		notes: { memory: 2, report: 1 },
		harness: 0,
		settings: 3,
		sessions: 9,
		tokens: []
	};
	assert.deepEqual(
		stakeRows(stakes).map((r) => `${r.n} ${r.what}`),
		['1 project', '2 memories', '1 report', '3 settings']
	);
	const dirs = [
		{ name: 'a', git: true },
		{ name: 'b', git: false }
	];
	assert.equal(insideText(dirs), '2 directories, 1 with git');
	assert.equal(insideText([dirs[0]]), '1 git repository');
	assert.equal(insideText([]), 'no directories in it');
	assert.deepEqual(likelyProjects(dirs), ['a']);
	assert.equal(sentence('it lies in the workspace acme'), 'It lies in the workspace acme.');
});
