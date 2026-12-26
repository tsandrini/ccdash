import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Project } from './api/types.ts';
import { cardFacts } from './project-card.ts';

const none = {
	project: 'shop',
	issues: [],
	closed: [],
	memories: [],
	docs: [],
	reports: [],
	latest: null
} as unknown as Project;

test('a card counts what there is, and says nothing of what there is none of', () => {
	assert.equal(cardFacts(none).empty, true);
	assert.deepEqual(cardFacts(none).others, []);
	const some = {
		...none,
		issues: [
			{ priority: 'high', in_progress: true },
			{ priority: 'low', in_progress: false },
			{ priority: 'normal', in_progress: false }
		],
		memories: [{}],
		reports: [{}, {}]
	} as unknown as Project;
	const facts = cardFacts(some);
	assert.deepEqual(
		[facts.open, facts.high, facts.low, facts.inProgress, facts.empty],
		[3, 1, 1, 1, false]
	);
	assert.deepEqual(facts.others, ['1 memory', '2 reports']);
});
