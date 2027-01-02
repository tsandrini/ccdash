import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Project } from './api/types.ts';
import { touchedAt } from './project-card.ts';

const none = {
	project: 'shop',
	issues: [],
	closed: [],
	memories: [],
	docs: [],
	reports: [],
	latest: null
} as unknown as Project;

test('a project was touched when its newest note was, of any kind', () => {
	assert.equal(touchedAt(none), 0);
	const some = {
		...none,
		issues: [{ updated_at: 3 }],
		closed: [{ updated_at: 9 }],
		memories: [{ updated_at: 5 }]
	} as unknown as Project;
	assert.equal(touchedAt(some), 9);
	assert.equal(touchedAt({ ...some, latest: { logged_at: 12 } } as unknown as Project), 12);
});
