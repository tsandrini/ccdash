// What the browser's tab says: the number that waits, a dev server's mark,
// then the page's own title.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { titled } from '../src/lib/tab-title.ts';

test('the number that waits comes first, and none is not said', () => {
	assert.equal(titled('Sessions · ccdash', '', 3), '(3) Sessions · ccdash');
	assert.equal(titled('Sessions · ccdash', '', 0), 'Sessions · ccdash');
});

test("a dev server's mark stands between them", () => {
	assert.equal(
		titled('Sessions · ccdash', '◆ ccdash real', 2),
		'(2) ◆ ccdash real · Sessions · ccdash'
	);
	assert.equal(titled('', '◆ ccdash real', 0), '◆ ccdash real · ');
});
