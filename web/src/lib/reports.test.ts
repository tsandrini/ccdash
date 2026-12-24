// Reports: where one belongs, and a stretch of its abstract as plain text.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { publishedAt, readable, whereOf } from './reports.ts';

test('where a report belongs names the workspace only when asked', () => {
	const inProject = { workspace: 'acme', project: 'shop' };
	const wide = { workspace: 'acme', project: null };
	assert.equal(whereOf(inProject, true), 'acme / shop');
	assert.equal(whereOf(inProject, false), 'shop');
	assert.equal(whereOf(wide, true), 'acme');
	assert.equal(whereOf(wide, false), '');
});

test('an abstract reads as text: no links, emphasis, ticks or list marks', () => {
	assert.equal(
		readable(
			'**The archive is 8-bit.** `force_8bit: true` in\n\n- [[fleet-store]]\n## Next\n1. done'
		),
		'The archive is 8-bit. force_8bit: true in fleet-store Next done'
	);
	assert.equal(readable('a [single] bracket stays'), 'a [single] bracket stays');
	assert.equal(readable('  \n '), '');
});

test('a report without a record of its publish was published when its note changed', () => {
	assert.equal(publishedAt({ published_at: 5, updated_at: 9 }), 5);
	assert.equal(publishedAt({ published_at: null, updated_at: 7 }), 7);
});
