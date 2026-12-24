import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { HarnessEntry, HarnessOn } from './api/types.ts';
import { onKind, onSummary, onText, publishReach } from './harness-machines.ts';

const on = (host: string, over: Partial<HarnessOn> = {}): HarnessOn => ({
	host,
	entry: 1,
	version: 3,
	state: 'written',
	why: null,
	at: 0,
	...over
});
const entry = (version: number | null, over: object = {}): HarnessEntry =>
	({
		published: version && { version },
		removed_at: null,
		drafts: [],
		...over
	}) as unknown as HarnessEntry;

test('a machine stands to the version that is published', () => {
	assert.equal(onKind(on('desk'), entry(3)), 'current');
	assert.equal(onKind(on('desk'), entry(4)), 'behind');
	assert.equal(onText(on('desk'), entry(4)), 'has version 3; version 4 is on its way');
	assert.equal(onKind(on('desk', { state: 'changed' }), entry(3)), 'changed');
	assert.equal(onKind(on('desk'), entry(3, { removed_at: 5 })), 'behind');
});

test('the summary counts who has it and names what holds the others', () => {
	const all = [
		on('desk'),
		on('laptop', { version: null, state: 'taken', why: '`x` is there already' }),
		on('tower', { version: 2 })
	];
	const summary = onSummary(all, entry(3));
	assert.equal(summary?.label, '1 of 3');
	assert.deepEqual(summary?.held, ['taken']);
	assert.equal(summary?.title, 'desk: as published\nlaptop: name taken\ntower: on its way');
	assert.equal(onSummary([], entry(3)), null);
	assert.equal(onSummary(all, entry(null)), null);
	assert.equal(onSummary(all, entry(3, { removed_at: 5 })), null);
});

test('a change on a machine points to its draft only while one waits', () => {
	const changed = on('desk', { state: 'changed', why: '`a.md` was changed here' });
	assert.equal(onText(changed, entry(3)), '`a.md` was changed here.');
	const drafts = [{ origin: { kind: 'machine', detail: 'desk', token: null } }];
	assert.match(onText(changed, entry(3, { drafts })), /waits under Drafts/);
	assert.doesNotMatch(
		onText(changed, entry(3, { drafts: [{ origin: { kind: 'machine', detail: 'x' } }] })),
		/Drafts/
	);
});

test('publishing says which machines it does not reach', () => {
	assert.doesNotMatch(publishReach([on('desk')], entry(3)), /Not written/);
	const taken = on('laptop', { version: null, state: 'taken' });
	assert.match(publishReach([on('desk'), taken], entry(3)), /Not written on laptop \(name taken\)/);
});
