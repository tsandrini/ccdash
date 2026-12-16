// A token's row in Settings › Devices: what its badge says, and which of
// its actions are off for what the token is.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Permission, Token } from '../api/types.ts';
import {
	ENDING_DAYS,
	statusLabel,
	tokenStatus,
	whyOff,
	type Onlooker,
	type RowAction
} from './tokens.ts';

const DAY = 86_400_000;
const NOW = 1_800_000_000_000;

const token = (over: Partial<Token>): Token => ({
	id: 1,
	label: 'CI',
	user_agent: null,
	created_at: NOW - DAY,
	last_seen_at: null,
	expires_at: null,
	kind: 'key',
	preset: null,
	codes: ['sessions:read'],
	workspaces: null,
	sees_more: false,
	current: false,
	ended: false,
	show_private: false,
	reveal_until: null,
	...over
});

/** The badge of a key with `left` of its life remaining. */
const badge = (left: number) => statusLabel(tokenStatus(token({ expires_at: NOW + left }), NOW));

test('a token that does not expire works', () => {
	assert.deepEqual(tokenStatus(token({}), NOW), { state: 'works' });
	assert.deepEqual(tokenStatus(token({ kind: 'device' }), NOW), { state: 'works' });
	assert.equal(statusLabel({ state: 'works' }), 'works');
});

test('a key says when it ends from seven days before its end', () => {
	assert.equal(ENDING_DAYS, 7);
	assert.equal(badge(30 * DAY), 'works');
	assert.equal(badge(7 * DAY + 1), 'works');
	assert.equal(badge(7 * DAY), 'ends in 7 days');
	assert.equal(badge(3 * DAY + 3_600_000), 'ends in 3 days');
	assert.equal(badge(1.4 * DAY), 'ends in 1 day');
	assert.equal(badge(DAY), 'ends in 1 day');
	assert.equal(badge(DAY - 1), 'ends within a day');
	assert.equal(badge(60_000), 'ends within a day');
});

test('a key is ended on the word of the hub alone', () => {
	const past = token({ expires_at: NOW - DAY, ended: true });
	assert.deepEqual(tokenStatus(past, NOW), { state: 'ended' });
	assert.equal(statusLabel({ state: 'ended' }), 'ended');
	// this device's clock is ahead: the hub has not said that it ended
	const skewed = token({ expires_at: NOW - 60_000 });
	assert.equal(tokenStatus(skewed, NOW).state, 'ending');
	assert.equal(statusLabel(tokenStatus(skewed, NOW)), 'ends within a day');
	// and behind: the hub's word stands
	assert.equal(tokenStatus(token({ expires_at: NOW + DAY, ended: true }), NOW).state, 'ended');
});

test("a device's expiry is its link waiting to be opened", () => {
	const waiting = token({ kind: 'device', expires_at: NOW + 3_600_000 });
	assert.deepEqual(tokenStatus(waiting, NOW), { state: 'unopened' });
	assert.equal(statusLabel({ state: 'unopened' }), 'link not opened');
});

const ACTIONS: RowAction[] = ['rename', 'grant', 'renew', 'revoke'];
const owner: Onlooker = {
	who: 'This device',
	held: new Set<Permission>(['sessions:read', 'sessions:stop', 'devices:manage']),
	devKey: false
};
/** Which actions are off on a row, each with its reason. */
const off = (t: Token, onlooker = owner) =>
	Object.fromEntries(
		ACTIONS.map((action) => [action, whyOff(action, t, onlooker)]).filter(([, why]) => why)
	);

test('a key within reach is renamed, regranted, renewed and revoked', () => {
	assert.deepEqual(off(token({})), {});
	assert.deepEqual(off(token({ current: true })), {});
});

test('a token that holds more than the caller is out of its reach', () => {
	const why = 'This key may not change a token that holds more than its own';
	const limited: Onlooker = { ...owner, who: 'This key', held: new Set(['devices:manage']) };
	assert.deepEqual(off(token({}), limited), {
		rename: why,
		grant: why,
		renew: why,
		revoke: why
	});
	// also an ended one: the hub refuses its renewal the same way
	assert.equal(whyOff('renew', token({ ended: true }), limited), why);
});

test('a token that sees more workspaces than the caller is out of its reach', () => {
	const why = 'This key may not change a token that sees more workspaces than its own';
	const held: Onlooker = { ...owner, who: 'This key' };
	// NOTE: the hub says so (`sees_more`): the caller does not know the other names
	assert.deepEqual(off(token({ sees_more: true }), held), {
		rename: why,
		grant: why,
		renew: why,
		revoke: why
	});
	assert.deepEqual(off(token({ workspaces: ['acme'], sees_more: true }), held).revoke, why);
	// one held to what the caller sees is within its reach
	assert.deepEqual(off(token({ workspaces: ['acme'] }), held), {});
	// what it holds is said first: that is the refusal the hub gives first
	const less: Onlooker = { ...held, held: new Set(['devices:manage']) };
	assert.equal(
		whyOff('revoke', token({ sees_more: true }), less),
		'This key may not change a token that holds more than its own'
	);
});

test('an ended key is only renewed or revoked', () => {
	const ended = token({ expires_at: NOW - DAY, ended: true });
	assert.deepEqual(off(ended), {
		rename: 'It has ended: renew it first',
		grant: 'It has ended: renew it first'
	});
});

test('only a key is renewed', () => {
	assert.deepEqual(off(token({ kind: 'device' })), { renew: 'Only a key is renewed' });
	const waiting = token({ kind: 'device', expires_at: NOW + 3_600_000 });
	assert.deepEqual(off(waiting), { renew: 'Only a key is renewed' });
});

test("the dev server's own key is not revoked through the dev server", () => {
	const dev: Onlooker = { ...owner, who: 'This key', devKey: true };
	const why = "The dev server signs with this key: it is ended in the hub's own Devices settings";
	assert.deepEqual(off(token({ current: true }), dev), { revoke: why });
	// another row, and its own row in a browser signed in with it, are revoked
	assert.deepEqual(off(token({}), dev), {});
	assert.deepEqual(off(token({ current: true }), { ...dev, devKey: false }), {});
});
