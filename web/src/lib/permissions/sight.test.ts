// Which workspaces a token sees, as the dialogs of Settings › Devices
// ask it of the hub: all or a list, never a guess between leaving the
// limit as it is and lifting it; that a caller is offered only what it
// sees itself; and the line that says a limit is no wall.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Permission } from '../api/types.ts';
import { PERMISSIONS, PRESETS } from '../permissions.ts';
import {
	limitBody,
	limitChange,
	limitOf,
	limitProblem,
	listed,
	offered,
	reaching,
	reachWarning,
	sameLimit,
	seesLabel,
	seesTitle,
	startingLimit,
	ticked,
	whyNotAll
} from './sight.ts';

const codesOf = (name: string) => PRESETS.find((p) => p.name === name)!.codes;

test('a token starts the dialog with the limit it has', () => {
	assert.equal(limitOf({ workspaces: null }), null);
	const held = { workspaces: ['acme'] };
	const limit = limitOf(held)!;
	assert.deepEqual(limit, ['acme']);
	// a copy: ticking in the dialog leaves the listed token as it is
	limit.push('personal');
	assert.deepEqual(held.workspaces, ['acme']);
});

test('a new token says its limit in words: null for all, the names otherwise', () => {
	assert.deepEqual(limitBody(null), { workspaces: null });
	assert.deepEqual(limitBody(['acme', 'personal']), { workspaces: ['acme', 'personal'] });
	// NOTE: an empty list is said as it is: the hub refuses it, it is never "all"
	assert.deepEqual(limitBody([]), { workspaces: [] });
});

test('a change says the limit only when it differs: left out, the hub keeps it', () => {
	assert.deepEqual(limitChange(null, null), {});
	assert.deepEqual(limitChange(['acme', 'personal'], ['personal', 'acme']), {});
	assert.deepEqual(limitChange(null, ['acme']), { workspaces: ['acme'] });
	assert.deepEqual(limitChange(['acme'], ['acme', 'personal']), {
		workspaces: ['acme', 'personal']
	});
	// lifting a limit is null, in words
	assert.deepEqual(limitChange(['acme'], null), { workspaces: null });
	assert.ok('workspaces' in limitChange(['acme'], null));
});

test('all workspaces is not the list of every workspace there is now', () => {
	assert.ok(sameLimit(null, null));
	assert.ok(sameLimit(['a', 'b'], ['b', 'a']));
	assert.ok(!sameLimit(null, ['a', 'b']));
	assert.ok(!sameLimit(['a'], null));
	assert.ok(!sameLimit(['a'], ['a', 'b']));
	assert.ok(!sameLimit(['a', 'b'], ['a', 'c']));
	assert.ok(sameLimit([], []));
});

test('a list with nothing in it cannot be asked for', () => {
	assert.equal(limitProblem(null), undefined);
	assert.equal(limitProblem(['acme']), undefined);
	assert.equal(limitProblem([]), 'Pick at least one workspace');
});

test('the field offers what the caller sees, and keeps a name the hub no longer shows', () => {
	assert.deepEqual(offered(['acme', 'personal'], null), [
		{ name: 'acme', gone: false },
		{ name: 'personal', gone: false }
	]);
	assert.deepEqual(offered(['acme', 'personal'], ['personal', 'old']), [
		{ name: 'acme', gone: false },
		{ name: 'personal', gone: false },
		{ name: 'old', gone: true }
	]);
	assert.deepEqual(offered([], null), []);
});

test('a box ticked or unticked keeps the list in the order shown', () => {
	const order = ['acme', 'personal', 'lab'];
	assert.deepEqual(ticked([], 'personal', true, order), ['personal']);
	assert.deepEqual(ticked(['personal'], 'acme', true, order), ['acme', 'personal']);
	assert.deepEqual(ticked(['acme', 'personal'], 'acme', false, order), ['personal']);
	// twice the same is once; unticking what is not ticked changes nothing
	assert.deepEqual(ticked(['acme'], 'acme', true, order), ['acme']);
	assert.deepEqual(ticked(['acme'], 'lab', false, order), ['acme']);
	// a name the field does not show goes last
	assert.deepEqual(ticked(['old'], 'lab', true, order), ['lab', 'old']);
});

test('a caller held to some workspaces hands out no more than those', () => {
	assert.equal(whyNotAll('This key', null), undefined);
	assert.equal(whyNotAll('This key', ['acme']), 'This key sees only acme and hands out no more');
	assert.equal(
		whyNotAll('This device', ['acme', 'personal']),
		'This device sees only acme and personal and hands out no more'
	);
	assert.equal(whyNotAll('This key', []), 'This key sees no workspace and hands out none');
	// a new token starts with its maker's limit, as the hub gives it one
	assert.equal(startingLimit(null), null);
	assert.equal(startingLimit(undefined), null);
	const own = ['acme'];
	const start = startingLimit(own)!;
	assert.deepEqual(start, ['acme']);
	start.push('personal');
	assert.deepEqual(own, ['acme']);
});

test('names are said as a sentence says them', () => {
	assert.equal(listed([]), '');
	assert.equal(listed(['acme']), 'acme');
	assert.equal(listed(['acme', 'personal']), 'acme and personal');
	assert.equal(listed(['acme', 'personal', 'lab']), 'acme, personal and lab');
});

test('a row says a limit, not its absence', () => {
	const row = (workspaces: string[] | null, sees_more = false) =>
		seesLabel({ workspaces, sees_more }, 'This key');
	assert.equal(row(null), null);
	assert.equal(row(['acme']), 'sees only acme');
	assert.equal(row(['acme', 'personal']), 'sees only acme and personal');
	assert.equal(row(['acme', 'personal', 'lab']), 'sees only 3 workspaces');
	assert.equal(row([]), 'sees no workspace');
	// a token that sees more than the caller: the hub names only the caller's own
	assert.equal(row(null, true), 'sees more than this key');
	assert.equal(row(['acme'], true), 'sees more than this key');
	assert.equal(
		seesLabel({ workspaces: null, sees_more: true }, 'This device'),
		'sees more than this device'
	);
	const title = (workspaces: string[] | null, sees_more = false) =>
		seesTitle({ workspaces, sees_more }, 'This key');
	assert.equal(title(null), 'It sees every workspace');
	assert.match(title(['acme', 'personal', 'lab']), /^It sees only acme, personal and lab: /);
	assert.equal(title(['acme'], true), 'It sees acme and workspaces this key does not see');
	assert.equal(title(null, true), 'It sees workspaces this key does not see');
	assert.match(title([]), /it sees nothing$/);
});

test('a limit is no wall for a permission marked "more", and the dialog says so', () => {
	const marked = PERMISSIONS.filter((p) => p.hint === 'escalation').map((p) => p.code);
	assert.ok(marked.includes('sessions:launch') && marked.includes('shells:use'));
	// NOTE: notifications are held to the device's own token: they reach no further
	assert.ok(!marked.includes('push:manage'));
	assert.deepEqual(
		reaching(codesOf('owner'), PERMISSIONS).map((p) => p.code),
		marked
	);
	assert.deepEqual(reaching(codesOf('observer'), PERMISSIONS), []);
	assert.deepEqual(reaching(codesOf('read-only'), PERMISSIONS), []);

	// no line for a token that sees all, nor for one that only reads and is told
	assert.equal(reachWarning(null, codesOf('owner'), PERMISSIONS), undefined);
	assert.equal(reachWarning(['acme'], codesOf('observer'), PERMISSIONS), undefined);
	assert.equal(reachWarning(['acme'], codesOf('read-only'), PERMISSIONS), undefined);
	assert.equal(reachWarning([], codesOf('owner'), PERMISSIONS), undefined);

	const one: Permission[] = ['sessions:read', 'sessions:launch'];
	assert.equal(
		reachWarning(['acme'], one, PERMISSIONS),
		'Sees only acme, but may start sessions on a machine: that reaches beyond it.'
	);
	const two: Permission[] = ['sessions:launch', 'shells:use'];
	assert.equal(
		reachWarning(['acme', 'personal'], two, PERMISSIONS),
		'Sees only acme and personal, but may start sessions on a machine (and what 1 more permission marked "more" allow): that reaches beyond them.'
	);
	const all = reachWarning(['acme'], codesOf('owner'), PERMISSIONS)!;
	assert.match(all, /^Sees only acme, but may send prompts and messages to sessions/);
	assert.ok(all.includes(`(and what ${marked.length - 1} more permissions marked "more" allow)`));
	assert.ok(all.endsWith(': that reaches beyond it.'));
});
