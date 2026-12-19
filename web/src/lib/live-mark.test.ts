// The mark before a dev server's titles: put there once, whatever the
// page's own title is.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { marked } from './live-mark.ts';

const MARK = '◆ ccdash real';

test('a title gets the mark before it', () => {
	assert.equal(marked('Sessions · ccdash', MARK), '◆ ccdash real · Sessions · ccdash');
	assert.equal(marked('', MARK), '◆ ccdash real · ');
});

test('a marked title stays as it is', () => {
	const once = marked('Sessions · ccdash', MARK);
	assert.equal(marked(once, MARK), once);
});

test("another server's mark is not this one's", () => {
	assert.equal(
		marked('◆ ccdash demo · Sessions · ccdash', MARK),
		'◆ ccdash real · ◆ ccdash demo · Sessions · ccdash'
	);
});
