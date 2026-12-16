// Ported from the author's own ACL module.
//
// The marks beside a permission: that every mark the hub's catalogue uses
// has its word and its meaning, and how a permission is said with it.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { PERMISSIONS } from '../permissions.ts';
import { HINTS, hintWords, spoken } from './hints.ts';

test('the marks are worded as the documentation words them', () => {
	assert.equal(hintWords('escalation')?.label, 'more');
	assert.equal(hintWords('sensitive')?.label, 'care');
});

test('a permission without a mark has no words for one', () => {
	assert.equal(hintWords(null), null);
	// a mark of a newer hub, which this panel does not know
	assert.equal(hintWords('unheard' as never), null);
});

test("every mark of the hub's catalogue has a word and a meaning", () => {
	const marks = new Set(PERMISSIONS.map((p) => p.hint).filter((hint) => hint !== null));
	assert.deepEqual([...marks].sort(), Object.keys(HINTS).sort());
	for (const mark of marks) {
		const words = hintWords(mark);
		assert.ok(words?.label && words.meaning.endsWith('.'), mark);
	}
});

test('notifications carry no mark: a button on one needs its own permission', () => {
	const push = PERMISSIONS.find((p) => p.code === 'push:manage')!;
	assert.equal(push.hint, null);
	assert.ok(!spoken(push).includes('(more)'));
});

test('a permission is said with its code, its mark and what it allows', () => {
	const of = (code: string) => PERMISSIONS.find((p) => p.code === code)!;
	assert.equal(spoken(of('sessions:stop')), 'sessions:stop: Stop and interrupt sessions');
	assert.equal(
		spoken(of('shells:use')),
		'shells:use (more): Open, attach, name and end shells on the machines'
	);
	assert.equal(
		spoken(of('private:view')),
		'private:view (care): Show private projects on this device'
	);
});
