import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { HarnessEntry, HarnessVersion, HarnessView } from './api/types';
import { becameOf, proposalTitle, waitingIn, type ProposalItem } from './proposals.ts';

const version = (n: number, over: Partial<HarnessVersion> = {}): HarnessVersion => ({
	version: n,
	state: 'draft',
	base: null,
	origin: { kind: 'session', detail: 's1', token: null },
	note: 'why',
	bytes: 10,
	lines: 1,
	files: 1,
	applies: { when: 'always' },
	found: null,
	merged: null,
	created_at: 100 * n,
	decided_at: null,
	decided_by: null,
	...over
});
const entry = (id: number, over: Partial<HarnessEntry> = {}): HarnessEntry => ({
	id,
	kind: 'skill',
	scope: { at: 'everywhere' },
	name: 'release',
	created_at: 1,
	updated_at: 1,
	removed_at: null,
	removed_by: null,
	published: null,
	drafts: [],
	...over
});
const view = (versions: HarnessVersion[]): HarnessView => ({
	entry: entry(1),
	versions,
	shown: versions[0]?.version ?? 1,
	files: [],
	warnings: [],
	behind: [],
	log: []
});
const item = (over: Partial<ProposalItem> = {}): ProposalItem => ({
	kind: 'proposal',
	id: 9,
	at: 200,
	entry: 1,
	version: 2,
	entry_kind: 'skill',
	name: 'release',
	workspace: null,
	...over
});

test('what waits is of sessions and machines, the longest first', () => {
	const panel = { kind: 'panel', detail: 'Phone', token: 3 } as const;
	const machine = { kind: 'machine', detail: 'desk', token: null } as const;
	const waiting = waitingIn([
		entry(1, { drafts: [version(5), version(4, { origin: panel })] }),
		entry(2, { drafts: [version(1, { origin: machine })] })
	]);
	assert.deepEqual(
		waiting.map((w) => [w.entry.id, w.draft.version]),
		[
			[2, 1],
			[1, 5]
		]
	);
	assert.equal(proposalTitle(waiting[0]), 'The skill was changed on desk');
	assert.equal(proposalTitle(waiting[1]), 'Claude proposes a new skill');
	const known = entry(1, { published: version(1, { state: 'published' }) });
	assert.equal(
		proposalTitle({ entry: known, draft: version(2) }),
		'Claude proposes a change to the skill'
	);
});

test('a line follows its proposal through a merge, a decision and the next proposal', () => {
	const of = (versions: HarnessVersion[]) => becameOf(item(), view(versions));
	assert.deepEqual(of([version(2)]), {
		state: 'waiting',
		version: 2,
		says: 'waits for you',
		why: 'why'
	});
	assert.equal(of([version(2, { state: 'rejected' })]).state, 'rejected');
	assert.equal(of([version(2, { state: 'withdrawn' })]).state, 'withdrawn');
	assert.equal(of([version(2, { state: 'published' })]).says, 'published as version 2');
	// merged: another number, as old as it was
	const merged = version(4, { created_at: 200, merged: 3 });
	assert.deepEqual(of([version(3, { state: 'published' }), merged]), {
		state: 'waiting',
		version: 4,
		says: 'waits for you',
		why: 'why'
	});
	const after = version(4, { created_at: 200, merged: 3, state: 'replaced' });
	assert.equal(of([version(5, { state: 'published' }), after]).state, 'published');
	assert.equal(of([version(3)]).state, 'replaced', 'its maker drafted another in its place');
	assert.equal(becameOf(item(), null).state, 'gone');
});
