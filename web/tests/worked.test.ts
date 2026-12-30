import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { HostWorktrees } from '../src/lib/api/types.ts';
import { workedNow } from '../src/lib/worked.ts';

const hosts = (sessions: Record<string, string[]>) =>
	[
		{
			host: 'a',
			at: 0,
			worktrees: Object.entries(sessions).map(([path, s]) => ({ path, sessions: s }))
		}
	] as unknown as HostWorktrees[];

test('a session stays with a worktree when its next turn changed nothing yet', () => {
	const first = workedNow({}, hosts({ '/w/fix': ['s1'], '/w/idle': [] }));
	assert.deepEqual(first, { 'a:/w/fix': ['s1'] });
	assert.equal(workedNow(first, hosts({ '/w/fix': [] })), first);
	assert.deepEqual(workedNow(first, hosts({ '/w/fix': ['s2'] })), { 'a:/w/fix': ['s1', 's2'] });
	assert.deepEqual(workedNow(first, hosts({})), {});
});
